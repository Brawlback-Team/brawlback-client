//! Wii titles from GameTDB, so game configs can be picked by name instead of typed by ID.
//!
//! The list is downloaded once, cached beside the client, and refreshed weekly. A stale cache is
//! still used when GameTDB is unreachable.

use crate::write_file_atomic;
use serde::Serialize;
use std::{
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime},
};

pub const GAMETDB_URL: &str = "https://www.gametdb.com/wiitdb.txt";
const DOLPHIN_TITLE_DATABASE_URL: &str =
    "https://raw.githubusercontent.com/dolphin-emu/dolphin/master/Data/Sys/wiitdb-en.txt";
const TITLE_DATABASE_URLS: [&str; 2] = [GAMETDB_URL, DOLPHIN_TITLE_DATABASE_URL];
pub const CACHE_DIRECTORY: &str = "GameTDB";
pub const CACHE_FILE: &str = "wiitdb.txt";
const REFRESH_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAX_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024;
pub const PAGE_SIZE: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GameTitle {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameTitlePage {
    pub entries: Vec<GameTitle>,
    pub total: usize,
    pub page: usize,
    pub page_count: usize,
}

/// Parses GameTDB's `ID = Title` list. The first line names the database rather than a title.
pub fn parse_titles(text: &str) -> Result<Vec<GameTitle>, String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if !lines
        .next()
        .is_some_and(|header| header.starts_with("TITLES = "))
    {
        return Err("The GameTDB title list has an unexpected format".into());
    }
    let mut titles = lines
        .filter_map(|line| {
            let (id, title) = line.split_once(" = ")?;
            let id = id.trim();
            let title = title.trim();
            let valid_id =
                (4..=6).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
            (valid_id && !title.is_empty()).then(|| GameTitle {
                id: id.into(),
                title: title.into(),
            })
        })
        .collect::<Vec<_>>();
    if titles.is_empty() {
        return Err("The GameTDB title list is empty".into());
    }
    titles.sort_by(|left, right| {
        left.title
            .to_lowercase()
            .cmp(&right.title.to_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(titles)
}

/// Every whitespace-separated term must appear in the ID or title. Preferred IDs (the player's own
/// games) come first; then an exact ID ranks first, then ID prefixes, then titles starting with the
/// query; ties keep alphabetical order.
pub fn search_titles(
    titles: &[GameTitle],
    query: &str,
    page: usize,
    preferred: &[String],
) -> GameTitlePage {
    let query = query.trim().to_lowercase();
    let terms = query.split_whitespace().collect::<Vec<_>>();
    let mut matches = titles
        .iter()
        .filter_map(|entry| {
            let id = entry.id.to_lowercase();
            let title = entry.title.to_lowercase();
            if !terms
                .iter()
                .all(|term| id.contains(term) || title.contains(term))
            {
                return None;
            }
            let rank = if query.is_empty() {
                3
            } else if id == query {
                0
            } else if id.starts_with(&query) {
                1
            } else if title.starts_with(&query) {
                2
            } else {
                3
            };
            Some(((!preferred.contains(&entry.id), rank), entry))
        })
        .collect::<Vec<_>>();
    // The list is already alphabetical, so a stable sort by rank keeps that order within a rank.
    matches.sort_by_key(|(rank, _)| *rank);

    let total = matches.len();
    let page_count = total.div_ceil(PAGE_SIZE).max(1);
    let page = page.min(page_count - 1);
    GameTitlePage {
        entries: matches
            .into_iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|(_, entry)| entry.clone())
            .collect(),
        total,
        page,
        page_count,
    }
}

fn cache_is_fresh(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < REFRESH_AFTER)
}

/// Returns the cached list, downloading a new copy when the cache is missing or a week old.
pub fn load_titles(
    cache_path: &Path,
    download: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<GameTitle>, String> {
    let cached = fs::read_to_string(cache_path)
        .ok()
        .and_then(|text| parse_titles(&text).ok());
    if let Some(titles) = &cached {
        if cache_is_fresh(cache_path) {
            return Ok(titles.clone());
        }
    }
    let downloaded = download().and_then(|text| {
        let titles = parse_titles(&text)?;
        if let Some(parent) = cache_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
        write_file_atomic(cache_path, text.as_bytes())?;
        Ok(titles)
    });
    match (downloaded, cached) {
        (Ok(titles), _) => Ok(titles),
        (Err(_), Some(titles)) => Ok(titles),
        (Err(error), None) => Err(format!(
            "Could not download the GameTDB title list: {error}"
        )),
    }
}

fn download_titles_from(
    mut download: impl FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let mut failures = Vec::new();
    for url in TITLE_DATABASE_URLS {
        match download(url).and_then(|text| {
            // Reject HTML error pages and truncated responses before selecting a source. The
            // caller parses the accepted response again before replacing its cache.
            parse_titles(&text).map(|_| text)
        }) {
            Ok(text) => return Ok(text),
            Err(error) => failures.push(format!("{url}: {error}")),
        }
    }
    Err(failures.join("; "))
}

pub fn download_titles() -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("Brawlback/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| error.to_string())?;
    download_titles_from(|url| {
        let bytes = client
            .get(url)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .and_then(reqwest::blocking::Response::bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > MAX_DOWNLOAD_BYTES {
            return Err("the response was unexpectedly large".into());
        }
        String::from_utf8(bytes.to_vec()).map_err(|_| "the response was not valid UTF-8".into())
    })
}

static TITLES: OnceLock<Mutex<Option<Vec<GameTitle>>>> = OnceLock::new();

/// Searches the title list, loading it on first use. A failed load is retried on the next search.
pub fn search_cached(
    cache_path: &Path,
    query: &str,
    page: usize,
    preferred: &[String],
) -> Result<GameTitlePage, String> {
    let mut titles = TITLES
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| "The GameTDB title list is unavailable".to_string())?;
    if titles.is_none() {
        *titles = Some(load_titles(cache_path, download_titles)?);
    }
    Ok(search_titles(
        titles.as_deref().unwrap_or_default(),
        query,
        page,
        preferred,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "TITLES = https://www.gametdb.com (type: Wii language: EN version: 1)\n\
        RSBE01 = Super Smash Bros. Brawl\n\
        RSBP01 = Super Smash Bros. Brawl\n\
        RSBJ01 = Dairantou Smash Brothers X\n\
        RMCE01 = Mario Kart Wii\n\
        WSBE = Smash Puzzle\n\
        bad line\n\
        TOOLONGID = Ignored\n";

    #[test]
    #[ignore = "downloads from gametdb.com"]
    fn downloads_and_parses_the_live_list() {
        let titles = parse_titles(&download_titles().expect("download GameTDB list")).unwrap();
        for id in ["RSBE01", "GALE01"] {
            assert!(titles.iter().any(|title| title.id == id), "{id} is missing");
        }
    }

    #[test]
    fn download_falls_back_after_http_or_format_failure() {
        let mut requested = Vec::new();
        let text = download_titles_from(|url| {
            requested.push(url.to_string());
            if url == GAMETDB_URL {
                Err("502 Bad Gateway".into())
            } else {
                Ok(FIXTURE.into())
            }
        })
        .expect("fallback title database");
        assert_eq!(text, FIXTURE);
        assert_eq!(requested, TITLE_DATABASE_URLS);

        let mut requested = Vec::new();
        let text = download_titles_from(|url| {
            requested.push(url.to_string());
            if url == GAMETDB_URL {
                Ok("<html>temporary error</html>".into())
            } else {
                Ok(FIXTURE.into())
            }
        })
        .expect("fallback after invalid response");
        assert_eq!(text, FIXTURE);
        assert_eq!(requested, TITLE_DATABASE_URLS);
    }

    #[test]
    fn download_reports_every_source_failure() {
        let error = download_titles_from(|url| Err(format!("{url} unavailable"))).unwrap_err();
        for url in TITLE_DATABASE_URLS {
            assert!(error.contains(url));
        }
    }

    #[test]
    fn parses_and_sorts_titles() {
        let titles = parse_titles(FIXTURE).expect("parse fixture");
        assert_eq!(titles.len(), 5);
        assert_eq!(titles[0].title, "Dairantou Smash Brothers X");
        assert!(titles.iter().all(|title| title.id != "TOOLONGID"));
        assert!(parse_titles("RSBE01 = No header").is_err());
    }

    #[test]
    fn search_ranks_ids_and_paginates() {
        let titles = parse_titles(FIXTURE).unwrap();
        let ids = |page: GameTitlePage| {
            page.entries
                .into_iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(search_titles(&titles, "rsbe01", 0, &[])), ["RSBE01"]);
        assert_eq!(
            ids(search_titles(&titles, "smash bros", 0, &[])),
            ["RSBE01", "RSBP01"]
        );
        // "smash" prefixes one title; the other matches only inside their titles.
        assert_eq!(
            ids(search_titles(&titles, "smash", 0, &[])),
            ["WSBE", "RSBJ01", "RSBE01", "RSBP01"]
        );
        // ID prefixes outrank title matches and stay alphabetical by title among themselves.
        assert_eq!(
            ids(search_titles(&titles, "rsb", 0, &[])),
            ["RSBJ01", "RSBE01", "RSBP01"]
        );

        let many = (0..45)
            .map(|index| GameTitle {
                id: format!("T{index:05}"),
                title: format!("Title {index:02}"),
            })
            .collect::<Vec<_>>();
        let first = search_titles(&many, "", 0, &[]);
        assert_eq!(
            (first.total, first.page_count, first.entries.len()),
            (45, 3, 20)
        );
        let last = search_titles(&many, "", 2, &[]);
        assert_eq!(last.entries.len(), 5);
        assert_eq!(search_titles(&many, "", 99, &[]).page, 2);
        let empty = search_titles(&many, "zzz", 0, &[]);
        assert_eq!((empty.total, empty.page_count), (0, 1));

        // The player's own games come first, ahead of better text matches.
        let owned = ["RSBP01".to_string(), "WSBE".to_string()];
        assert_eq!(
            ids(search_titles(&titles, "smash", 0, &owned)),
            ["WSBE", "RSBP01", "RSBJ01", "RSBE01"]
        );
        let last_page = search_titles(&many, "", 2, &["T00044".to_string()]);
        assert!(last_page.entries.iter().all(|entry| entry.id != "T00044"));
    }

    #[test]
    fn cache_is_reused_refreshed_and_kept_when_offline() {
        let root = std::env::temp_dir().join(format!("brawlback-gametdb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cache = root.join(CACHE_DIRECTORY).join(CACHE_FILE);

        let error = load_titles(&cache, || Err("offline".into())).unwrap_err();
        assert!(error.contains("offline"));

        let titles = load_titles(&cache, || Ok(FIXTURE.into())).expect("download");
        assert_eq!(titles.len(), 5);
        assert!(cache.is_file());

        // A fresh cache is used without downloading.
        let cached = load_titles(&cache, || panic!("fresh cache must not download")).unwrap();
        assert_eq!(cached, titles);

        // A stale cache survives a failed refresh.
        let stale = SystemTime::now() - REFRESH_AFTER - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&cache)
            .and_then(|file| file.set_modified(stale))
            .expect("age cache");
        assert_eq!(
            load_titles(&cache, || Err("offline".into())).unwrap(),
            titles
        );

        // Invalid downloads never replace the cache.
        assert_eq!(
            load_titles(&cache, || Ok("<html>error</html>".into())).unwrap(),
            titles
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }
}
