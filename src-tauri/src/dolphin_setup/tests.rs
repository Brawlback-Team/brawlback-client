use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use zip::write::SimpleFileOptions;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "brawlback-setup-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: impl AsRef<Path>, data: &[u8]) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn fixture(root: &Path, platform: Platform) {
    write(root.join(platform.executable()), b"executable");
    write(
        root.join("User/Launcher/Project+ Netplay Launcher.dol"),
        b"launcher",
    );
    write(root.join("User/Config/Dolphin.ini"), b"defaults");
    fs::create_dir_all(root.join("Sys")).unwrap();
    fs::create_dir_all(root.join("Dolphin.app/Contents/Resources/Sys")).unwrap();
}

fn release() -> Release {
    Release {
        tag_name: "v1.2.3".into(),
        prerelease: false,
        draft: false,
        assets: ["windows", "linux", "macos"]
            .into_iter()
            .map(|platform| Asset {
                id: 42,
                name: format!("Brawlback-1.2.3-{platform}-x86_64-complete.zip"),
                size: 100,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            })
            .collect(),
    }
}

#[test]
fn selects_matching_stable_release_and_rejects_incompatible_packages() {
    let mut release = release();
    for platform in [Platform::Windows, Platform::Linux, Platform::Mac] {
        assert!(select_asset(&release, platform, "x86_64")
            .unwrap()
            .name
            .contains(platform.release_name()));
    }
    assert!(select_asset(&release, Platform::Mac, "aarch64").is_ok());
    assert!(select_asset(&release, Platform::Linux, "aarch64").is_err());
    release.prerelease = true;
    assert!(select_asset(&release, Platform::Linux, "x86_64").is_err());
    release.prerelease = false;
    release.draft = true;
    assert!(select_asset(&release, Platform::Linux, "x86_64").is_err());
    release.draft = false;
    release.assets[1].size = MAX_PACKAGE + 1;
    assert!(select_asset(&release, Platform::Linux, "x86_64").is_err());
}

#[test]
fn a_failed_or_partial_download_cannot_be_accepted() {
    let temp = Temp::new();
    let path = temp.0.join("download.zip");
    let payload = b"complete package";
    let digest = format!("{:x}", Sha256::digest(payload));
    let report = |_: Progress| {};
    assert!(save_download(&payload[..5], &path, payload.len() as u64, &digest, &report).is_err());
    assert!(save_download(&payload[..], &path, 3, &digest, &report).is_err());
    assert!(save_download(
        &payload[..],
        &path,
        payload.len() as u64,
        &"0".repeat(64),
        &report
    )
    .is_err());
    save_download(&payload[..], &path, payload.len() as u64, &digest, &report).unwrap();
    assert_eq!(fs::read(path).unwrap(), payload);
}

#[test]
fn readiness_requires_complete_installation_and_retry_preserves_user_settings() {
    let temp = Temp::new();
    let root = &temp.0;
    let package = root.join(".installing/unpacked/Dolphin");
    assert!(!installed(root, Platform::Windows));
    fixture(&root.join("install"), Platform::Windows);
    assert!(
        !installed(root, Platform::Windows),
        "an interrupted setup has no completion record"
    );
    fixture(&package, Platform::Windows);
    write(root.join("User/Config/Dolphin.ini"), b"my settings");
    activate(root, &package, Platform::Windows, "stable").unwrap();
    assert!(installed(root, Platform::Windows));
    assert_eq!(
        fs::read(root.join("User/Config/Dolphin.ini")).unwrap(),
        b"my settings"
    );
    assert!(root
        .join("User/Launcher/Project+ Netplay Launcher.dol")
        .is_file());
    // An existing install succeeds without looking up a release, even with an invalid architecture.
    install(root, Platform::Windows, "unsupported", &|_| {
        panic!("unexpected download")
    })
    .unwrap();
    fs::remove_file(root.join("install/Dolphin.exe")).unwrap();
    assert!(!installed(root, Platform::Windows));
}

#[test]
fn failed_setup_does_not_mark_ready_or_replace_existing_files() {
    let temp = Temp::new();
    write(temp.0.join("User/Config/Dolphin.ini"), b"my settings");
    let package = temp.0.join(".installing/unpacked/Dolphin");
    write(package.join("Dolphin.exe"), b"missing support files");
    assert!(activate(&temp.0, &package, Platform::Windows, "stable").is_err());
    assert!(!installed(&temp.0, Platform::Windows));
    assert_eq!(
        fs::read(temp.0.join("User/Config/Dolphin.ini")).unwrap(),
        b"my settings"
    );
}

#[test]
fn simultaneous_setup_is_rejected_before_downloading() {
    let temp = Temp::new();
    let lock = File::create(temp.0.join("setup.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(install(&temp.0, Platform::Linux, "x86_64", &|_| panic!(
        "unexpected download"
    ))
    .unwrap_err()
    .contains("another client"));
}

fn archive(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
    for (name, content) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default().unix_permissions(0o755))
            .unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn archives_cannot_write_outside_the_dolphin_directory() {
    let temp = Temp::new();
    let zip = temp.0.join("package.zip");
    for name in [
        "../escaped",
        "Dolphin/../../escaped",
        "Other/file",
        "Dolphin/..\\escaped",
        "C:/escaped",
    ] {
        archive(&zip, &[(name, b"bad")]);
        assert!(extract_zip(&zip, &temp.0.join("out")).is_err(), "{name}");
    }
    assert!(!temp.0.join("escaped").exists());
    archive(
        &zip,
        &[
            ("Dolphin/Dolphin.AppImage", b"app"),
            (
                "Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
                b"launcher",
            ),
        ],
    );
    extract_zip(&zip, &temp.0.join("valid")).unwrap();
    validate_package(&temp.0.join("valid/Dolphin"), Platform::Linux).unwrap();
}

#[cfg(unix)]
#[test]
fn extracts_macos_framework_links_but_rejects_escaping_links() {
    let temp = Temp::new();
    let zip = temp.0.join("package.zip");
    let mut writer = zip::ZipWriter::new(File::create(&zip).unwrap());
    writer
        .start_file(
            "Dolphin/Framework/Versions/A/binary",
            SimpleFileOptions::default(),
        )
        .unwrap();
    writer.write_all(b"framework").unwrap();
    writer
        .add_symlink(
            "Dolphin/Framework/Versions/Current",
            "A",
            SimpleFileOptions::default(),
        )
        .unwrap();
    writer.finish().unwrap();
    extract_zip(&zip, &temp.0.join("valid")).unwrap();
    assert_eq!(
        fs::read(
            temp.0
                .join("valid/Dolphin/Framework/Versions/Current/binary")
        )
        .unwrap(),
        b"framework"
    );
    let mut writer = zip::ZipWriter::new(File::create(&zip).unwrap());
    writer
        .add_symlink(
            "Dolphin/link",
            "../../escaped",
            SimpleFileOptions::default(),
        )
        .unwrap();
    writer.finish().unwrap();
    assert!(extract_zip(&zip, &temp.0.join("invalid")).is_err());
}

#[test]
fn every_dolphin_command_uses_the_managed_user_directory() {
    let command = command_with_user(
        Path::new("Dolphin.exe"),
        Path::new("user data"),
        Platform::Windows,
    );
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["--user", "user data"]
    );
    assert!(command
        .get_envs()
        .any(|(key, value)| key == "BRAWLBACK_DOLPHIN_GITHUB_TOKEN" && value.is_none()));
}

#[test]
fn updates_compare_both_release_and_asset_identity() {
    let temp = Temp::new();
    let mut release = release();
    let asset = &release.assets[0];
    let package = temp.0.join(".installing/unpacked/Dolphin");
    fixture(&package, Platform::Windows);
    activate_record(
        &temp.0,
        &package,
        Platform::Windows,
        Installed {
            tag: release.tag_name.clone(),
            asset_id: asset.id,
            sha256: "a".repeat(64),
            from_local_archive: false,
            pinned: Some(false),
        },
    )
    .unwrap();
    assert!(matches_release(&temp.0, &release, asset, &"a".repeat(64)));
    assert!(!matches_release(&temp.0, &release, asset, &"b".repeat(64)));
    release.assets[0].id += 1;
    assert!(!matches_release(
        &temp.0,
        &release,
        &release.assets[0],
        &"a".repeat(64)
    ));
}

#[test]
fn update_changes_program_and_bundled_launchers_but_preserves_saves_and_settings() {
    let temp = Temp::new();
    let package = temp.0.join(".installing/unpacked/Dolphin");
    fixture(&package, Platform::Windows);
    activate(&temp.0, &package, Platform::Windows, "old").unwrap();
    write(temp.0.join("User/Config/Dolphin.ini"), b"my settings");
    write(temp.0.join("User/Wii/save.bin"), b"my save");
    fixture(&package, Platform::Windows);
    write(package.join("Dolphin.exe"), b"updated executable");
    write(
        package.join("User/Launcher/Project+ Netplay Launcher.dol"),
        b"updated launcher",
    );
    activate(&temp.0, &package, Platform::Windows, "new").unwrap();
    assert_eq!(
        fs::read(temp.0.join("install/Dolphin.exe")).unwrap(),
        b"updated executable"
    );
    assert_eq!(
        fs::read(
            temp.0
                .join("install/User/Launcher/Project+ Netplay Launcher.dol")
        )
        .unwrap(),
        b"updated launcher"
    );
    assert_eq!(
        fs::read(temp.0.join("User/Config/Dolphin.ini")).unwrap(),
        b"my settings"
    );
    assert_eq!(
        fs::read(temp.0.join("User/Wii/save.bin")).unwrap(),
        b"my save"
    );
    assert_eq!(
        fs::read(temp.0.join(".installing/previous/Dolphin.exe")).unwrap(),
        b"executable"
    );
}

#[test]
fn incomplete_activation_recovers_previous_installation_without_network() {
    let temp = Temp::new();
    let package = temp.0.join(".installing/unpacked/Dolphin");
    fixture(&package, Platform::Windows);
    activate(&temp.0, &package, Platform::Windows, "old").unwrap();
    fs::rename(temp.0.join("install"), temp.0.join(".installing/previous")).unwrap();
    install(&temp.0, Platform::Windows, "unsupported", &|_| {
        panic!("unexpected network check")
    })
    .unwrap();
    assert!(installed(&temp.0, Platform::Windows));
}

#[test]
fn failures_only_fall_back_when_an_installation_is_usable() {
    assert!(update_result(Err("offline".into()), true)
        .unwrap()
        .unwrap()
        .contains("Using your installed Dolphin"));
    assert!(update_result(Err("offline".into()), false).is_err());
    assert!(update_result(Ok(()), true).unwrap().is_none());
}

#[test]
fn running_dolphin_prevents_package_activation_across_clients() {
    let temp = Temp::new();
    let running = runtime_lock(&temp.0).unwrap();
    running.try_lock_shared().unwrap();
    assert!(idle_at(&temp.0).is_err());
    drop(running);
    let update = idle_at(&temp.0).unwrap();
    assert!(runtime_lock(&temp.0).unwrap().try_lock_shared().is_err());
    drop(update);
    runtime_lock(&temp.0).unwrap().try_lock_shared().unwrap();
}

#[test]
fn completed_lock_is_released_even_while_an_inherited_descriptor_exists() {
    let temp = Temp::new();
    let guard = idle_at(&temp.0).unwrap();
    let inherited = guard.try_clone().unwrap();
    drop(guard);
    let next = idle_at(&temp.0).expect("a completed operation must release its lock immediately");
    drop(next);
    drop(inherited);
}

#[test]
#[ignore = "downloads the live release; requires repository access"]
fn live_dolphin_setup() {
    let temp = Temp::new();
    let platform = Platform::current().unwrap();
    install(&temp.0, platform, std::env::consts::ARCH, &|p| {
        eprintln!("{}: {} / {}", p.phase, p.downloaded, p.total);
    })
    .unwrap();
    assert!(installed(&temp.0, platform));
    install(&temp.0, platform, "unsupported", &|_| {
        panic!("repeat startup downloaded again")
    })
    .unwrap();
    // A current installation only checks release metadata; it must not download again.
    install_mode(
        &temp.0,
        platform,
        std::env::consts::ARCH,
        Mode::Update,
        &|p| {
            assert_ne!(p.phase, "downloading");
            assert_ne!(p.phase, "installing");
        },
    )
    .unwrap();
    let marker = temp.0.join("install/.brawlback-install.json");
    let mut record: Installed = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    record.tag = "older-installed-release".into();
    fs::write(marker, serde_json::to_vec(&record).unwrap()).unwrap();
    write(
        temp.0.join("User/Config/user-check.ini"),
        b"preserve this setting",
    );
    install_mode(
        &temp.0,
        platform,
        std::env::consts::ARCH,
        Mode::Update,
        &|_| {},
    )
    .unwrap();
    assert!(installed(&temp.0, platform));
    assert_eq!(
        fs::read(temp.0.join("User/Config/user-check.ini")).unwrap(),
        b"preserve this setting"
    );
}

#[test]
fn every_platform_picks_a_zip_and_reports_the_installed_application() {
    let temp = Temp::new();
    for platform in [Platform::Windows, Platform::Linux, Platform::Mac] {
        let options = platform.picker_options();
        assert_eq!(options.filters[0].extensions, ["zip"]);
        assert!(options.title.contains(platform.label()));
        let root = temp.0.join(platform.label());
        let status = status_at(&root, platform);
        assert_eq!(
            status.application_path,
            root.join("install").join(platform.application())
        );
        assert_eq!(status.user_directory, root.join("User"));
    }
}

#[test]
fn invalid_or_wrong_platform_local_zips_preserve_the_installed_setup() {
    let temp = Temp::new();
    let root = temp.0.join("managed");
    let package = root.join(".installing/unpacked/Dolphin");
    fixture(&package, Platform::Windows);
    activate(&root, &package, Platform::Windows, "old").unwrap();
    write(root.join("User/Config/Dolphin.ini"), b"my settings");
    let zip = temp.0.join("local.zip");
    for entries in [
        vec![("Dolphin/Dolphin.AppImage", b"wrong platform".as_slice())],
        vec![("Dolphin/Dolphin.exe", b"missing support files".as_slice())],
        vec![("../escaped", b"unsafe".as_slice())],
    ] {
        archive(&zip, &entries);
        assert!(install_from_archive(&root, &zip, Platform::Windows, &|_| {}).is_err());
        assert!(installed(&root, Platform::Windows));
        assert_eq!(
            fs::read(root.join("install/Dolphin.exe")).unwrap(),
            b"executable"
        );
        assert_eq!(
            fs::read(root.join("User/Config/Dolphin.ini")).unwrap(),
            b"my settings"
        );
        assert!(!root.join(".installing").exists());
    }
    assert!(!temp.0.join("escaped").exists());
    write(&zip, b"not a ZIP");
    let fresh = temp.0.join("fresh");
    assert!(install_from_archive(&fresh, &zip, Platform::Windows, &|_| {}).is_err());
    assert!(!installed(&fresh, Platform::Windows));
    assert!(install_from_archive(
        &root,
        &temp.0.join("Dolphin.exe"),
        Platform::Windows,
        &|_| {}
    )
    .unwrap_err()
    .contains("ZIP"));
    File::create(&zip)
        .unwrap()
        .set_len(MAX_PACKAGE + 1)
        .unwrap();
    assert!(
        install_from_archive(&root, &zip, Platform::Windows, &|_| {})
            .unwrap_err()
            .contains("size")
    );
}

#[cfg(unix)]
fn local_linux_zip(path: &Path, launcher: &[u8], starts: bool) {
    archive(
        path,
        &[
            (
                "Dolphin/Dolphin.AppImage",
                if starts {
                    b"#!/bin/sh\n[ \"$1\" = --user ] && [ -d \"$2\" ] && [ \"$3\" = --version ]\n"
                } else {
                    b"#!/bin/sh\nexit 1\n"
                },
            ),
            (
                "Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
                launcher,
            ),
            ("Dolphin/User/Config/Dolphin.ini", b"package defaults"),
        ],
    );
}

#[cfg(unix)]
#[test]
fn local_zip_installs_and_updates_through_managed_storage_preserving_user_data() {
    let temp = Temp::new();
    let root = temp.0.join("managed");
    let zip = temp.0.join("Dolphin release.zip");
    local_linux_zip(&zip, b"first launcher", true);
    let bytes = fs::read(&zip).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    install_from_archive(&root, &zip, Platform::Linux, &|progress| {
        assert_eq!(progress.phase, "installing")
    })
    .unwrap();
    assert!(installed(&root, Platform::Linux));
    assert_eq!(fs::read(&zip).unwrap(), bytes);
    let status = status_at(&root, Platform::Linux);
    assert_eq!(
        status.application_path,
        root.join("install/Dolphin.AppImage")
    );
    assert_eq!(status.user_directory, root.join("User"));
    assert!(status.ready);
    assert!(
        status.version.is_none(),
        "a successful startup with no version is usable"
    );
    assert_eq!(status.update_mode, "manual");
    // A manual ZIP matching the latest stable asset must not be downloaded again.
    let release = release();
    assert!(matches_release(
        &root,
        &release,
        &release.assets[1],
        &digest
    ));
    assert!(!matches_release(
        &root,
        &release,
        &release.assets[1],
        &"a".repeat(64)
    ));
    write(root.join("User/Config/Dolphin.ini"), b"my settings");
    write(root.join("User/Wii/save.bin"), b"my save");
    local_linux_zip(&zip, b"replacement launcher", true);
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    assert_eq!(
        fs::read(root.join("install/User/Launcher/Project+ Netplay Launcher.dol")).unwrap(),
        b"replacement launcher"
    );
    assert_eq!(
        fs::read(root.join("User/Config/Dolphin.ini")).unwrap(),
        b"my settings"
    );
    assert_eq!(
        fs::read(root.join("User/Wii/save.bin")).unwrap(),
        b"my save"
    );
    fs::remove_file(zip).unwrap();
    assert!(status_at(&root, Platform::Linux).ready);
}

#[cfg(unix)]
#[test]
fn local_zip_startup_failures_and_running_dolphin_keep_the_working_installation() {
    let temp = Temp::new();
    let root = temp.0.join("managed");
    let zip = temp.0.join("Dolphin.zip");
    local_linux_zip(&zip, b"working launcher", true);
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    let original = fs::read(root.join("install/Dolphin.AppImage")).unwrap();
    local_linux_zip(&zip, b"broken launcher", false);
    assert!(install_from_archive(&root, &zip, Platform::Linux, &|_| {})
        .unwrap_err()
        .contains("startup check failed"));
    assert_eq!(
        fs::read(root.join("install/Dolphin.AppImage")).unwrap(),
        original
    );
    local_linux_zip(&zip, b"new launcher", true);
    let running = runtime_lock(&root).unwrap();
    running.try_lock_shared().unwrap();
    assert!(install_from_archive(&root, &zip, Platform::Linux, &|_| {})
        .unwrap_err()
        .contains("running"));
    assert_eq!(
        fs::read(root.join("install/User/Launcher/Project+ Netplay Launcher.dol")).unwrap(),
        b"working launcher"
    );
    drop(running);
    let setup = setup_lock(&root).unwrap();
    assert!(install_from_archive(&root, &zip, Platform::Linux, &|_| {})
        .unwrap_err()
        .contains("another client"));
    drop(setup);
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    assert_eq!(
        fs::read(root.join("install/User/Launcher/Project+ Netplay Launcher.dol")).unwrap(),
        b"new launcher"
    );
}

#[test]
#[ignore = "runs a local Dolphin release ZIP; set BRAWLBACK_TEST_DOLPHIN_ZIP"]
fn live_local_dolphin_zip_setup() {
    let source = PathBuf::from(
        std::env::var_os("BRAWLBACK_TEST_DOLPHIN_ZIP").expect("set BRAWLBACK_TEST_DOLPHIN_ZIP"),
    );
    let temp = Temp::new();
    let root = &temp.0;
    let platform = Platform::current().unwrap();
    write(root.join("User/Config/preserve.ini"), b"existing setting");
    write(root.join("User/Wii/preserve.bin"), b"existing save");
    install_from_archive(root, &source, platform, &|_| {}).unwrap();
    let status = status_at(root, platform);
    assert!(status.ready);
    assert!(
        status.version.is_some(),
        "the release should report its build version"
    );
    eprintln!("Detected Dolphin version: {}", status.version.unwrap());
    for file in [
        "Project+ Netplay Launcher.dol",
        "Project+ Offline Launcher.dol",
    ] {
        assert!(
            fs::metadata(root.join("install/User/Launcher").join(file))
                .unwrap()
                .len()
                > 0
        );
    }
    assert_eq!(
        fs::read(root.join("User/Config/preserve.ini")).unwrap(),
        b"existing setting"
    );
    assert_eq!(
        fs::read(root.join("User/Wii/preserve.bin")).unwrap(),
        b"existing save"
    );
    assert!(!root.join(".installing").exists());
    let record: Installed =
        serde_json::from_slice(&fs::read(root.join("install/.brawlback-install.json")).unwrap())
            .unwrap();
    assert!(record.from_local_archive);
    assert_eq!(
        record.sha256,
        format!("{:x}", Sha256::digest(fs::read(source).unwrap()))
    );
}

#[test]
fn versions_are_detected_from_dolphin_output_not_wrapper_messages() {
    for (output, expected) in [
        ("Brawlback Dolphin 60cf1c7\n", "60cf1c7"),
        (
            "wrapper: checking files\r\nDolphin 5.0-21460\r\n",
            "5.0-21460",
        ),
        ("Dolphin 2412\n", "2412"),
        ("Brawlback Dolphin DebugFast abcdefa\n", "DebugFast abcdefa"),
        (
            "Brawlback Dolphin nightly-2026-11-14-60cf1c7-dirty\n",
            "nightly-2026-11-14-60cf1c7-dirty",
        ),
    ] {
        assert_eq!(parse_version(output).as_deref(), Some(expected));
    }
    for output in [
        "",
        "Downloading 5.0",
        "Dolphin error 127",
        "Dolphin unknown",
        "Dolphin 5.0\u{1b}[0m",
        "unrelated 60cf1c7",
    ] {
        assert!(parse_version(output).is_none(), "{output}");
    }
}

#[test]
fn older_install_records_infer_update_mode_from_their_source() {
    let record: Installed =
        serde_json::from_str(r#"{"tag":"local archive","from_local_archive":true}"#).unwrap();
    assert!(record.is_pinned());
    let automatic: Installed = serde_json::from_str(r#"{"tag":"stable"}"#).unwrap();
    assert!(!automatic.is_pinned());
    let resumed: Installed =
        serde_json::from_str(r#"{"tag":"local archive","from_local_archive":true,"pinned":false}"#)
            .unwrap();
    assert!(!resumed.is_pinned());
}

#[cfg(unix)]
fn versioned_zip(path: &Path, version: &str) {
    let script = format!("#!/bin/sh\nprintf '%s\\n' 'Brawlback Dolphin {version}' >&2\n");
    archive(
        path,
        &[
            ("Dolphin/Dolphin.AppImage", script.as_bytes()),
            (
                "Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
                b"launcher",
            ),
            ("Dolphin/User/Config/Dolphin.ini", b"defaults"),
        ],
    );
}

#[cfg(unix)]
#[test]
fn selected_version_survives_failed_replacement_and_changes_after_success() {
    let temp = Temp::new();
    let root = temp.0.join("managed");
    let zip = temp.0.join("misleading-version.zip");
    versioned_zip(&zip, "5.0-100");
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    let first = status_at(&root, Platform::Linux);
    assert!(first.ready, "{:?}", first.problem);
    assert_eq!(first.version.as_deref(), Some("5.0-100"));
    local_linux_zip(&zip, b"broken", false);
    assert!(install_from_archive(&root, &zip, Platform::Linux, &|_| {}).is_err());
    let kept = status_at(&root, Platform::Linux);
    assert!(kept.ready);
    assert_eq!(kept.version.as_deref(), Some("5.0-100"));
    assert_eq!(kept.update_mode, "manual");
    versioned_zip(&zip, "60cf1c7");
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    assert_eq!(
        status_at(&root, Platform::Linux).version.as_deref(),
        Some("60cf1c7")
    );
    fs::remove_file(root.join("install/Dolphin.AppImage")).unwrap();
    let missing = status_at(&root, Platform::Linux);
    assert!(!missing.ready);
    assert!(missing.version.is_none());
    assert!(missing.problem.unwrap().contains("could not be found"));
}

#[cfg(unix)]
#[test]
fn manual_version_skips_release_lookup_until_latest_stable_is_selected() {
    let temp = Temp::new();
    let zip = temp.0.join("Dolphin.zip");
    let root = temp.0.join("managed");
    versioned_zip(&zip, "60cf1c7");
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    install_mode(&root, Platform::Linux, "unsupported", Mode::Update, &|_| {
        panic!("a pinned version must not check the server")
    })
    .unwrap();
    assert!(read_record(&root).unwrap().is_pinned());
    // The unchanged-latest branch resumes updates without discarding the known ZIP identity.
    let sha = read_record(&root).unwrap().sha256;
    resume_latest(&root).unwrap();
    assert!(!read_record(&root).unwrap().is_pinned());
    assert_eq!(read_record(&root).unwrap().sha256, sha);
    assert_eq!(status_at(&root, Platform::Linux).update_mode, "latest");
}

#[cfg(unix)]
#[test]
fn changing_an_executable_invalidates_the_detected_version() {
    let temp = Temp::new();
    let zip = temp.0.join("Dolphin.zip");
    let root = temp.0.join("managed");
    versioned_zip(&zip, "60cf1c7");
    install_from_archive(&root, &zip, Platform::Linux, &|_| {}).unwrap();
    let executable = root.join("install/Dolphin.AppImage");
    write(&executable, b"#!/bin/sh\necho 'Dolphin 5.0-99999'\n");
    assert_eq!(
        status_at(&root, Platform::Linux).version.as_deref(),
        Some("5.0-99999")
    );
    write(&executable, b"#!/bin/sh\nexit 1\n");
    let broken = status_at(&root, Platform::Linux);
    assert!(!broken.ready);
    assert!(broken.version.is_none());
    assert!(broken.problem.unwrap().contains("startup check failed"));
}

#[cfg(unix)]
#[test]
fn a_version_check_that_hangs_is_stopped() {
    let child = Command::new("sh")
        .args(["-c", "exec sleep 10"])
        .spawn()
        .unwrap();
    let started = Instant::now();
    assert!(
        wait_for_setup_child(child, Duration::from_millis(20), "Version check")
            .unwrap_err()
            .contains("did not finish")
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[cfg(target_os = "linux")]
#[test]
fn a_briefly_retained_write_handle_does_not_fail_the_startup_check() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let executable = temp.0.join("Dolphin.AppImage");
    write(
        &executable,
        b"#!/bin/sh\necho 'Brawlback Dolphin 60cf1c7'\n",
    );
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
    let writer = OpenOptions::new().write(true).open(&executable).unwrap();
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        drop(writer);
    });
    let version = probe_executable(&executable, &temp.0, Platform::Linux).unwrap();
    release.join().unwrap();
    assert_eq!(version.as_deref(), Some("60cf1c7"));
}

#[test]
fn bundled_portable_dolphin_is_detected_with_lowercase_user_folder() {
    let temp = Temp::new();
    let client_dir = temp.0.join("client");
    assert!(!has_bundled_dolphin_at(&client_dir, Platform::Windows));

    write(&client_dir.join("Dolphin/Dolphin.exe"), b"exe");
    write(&client_dir.join("Dolphin/Sys/placeholder"), b"sys");
    write(
        &client_dir.join("Dolphin/user/Launcher/Project+ Netplay Launcher.dol"),
        b"dol",
    );
    assert!(has_bundled_dolphin_at(&client_dir, Platform::Windows));
}

#[test]
fn extracts_dolphin_from_windows_vps_release_zip_with_backslash_entries() {
    let temp = Temp::new();
    let zip_path = temp.0.join("brawlback-latest-windows-x64.zip");
    archive(
        &zip_path,
        &[
            ("Brawlback Client\\Brawlback Client.exe", b"client"),
            ("Brawlback Client\\GameConfigs\\README.md", b"readme"),
            ("Brawlback Client\\Dolphin\\Dolphin.exe", b"dolphin"),
            ("Brawlback Client\\Dolphin\\Sys\\placeholder", b"sys"),
            (
                "Brawlback Client\\Dolphin\\user\\Launcher\\Project+ Netplay Launcher.dol",
                b"dol",
            ),
        ],
    );
    let unpacked = temp.0.join("unpacked");
    extract_vps_dolphin_zip(&zip_path, &unpacked).unwrap();
    validate_package(&unpacked.join("Dolphin"), Platform::Windows).unwrap();
    assert!(!unpacked.join("Brawlback Client.exe").exists());
    assert!(!unpacked.join("GameConfigs").exists());
}

#[test]
fn extracts_dolphin_from_complete_client_release_without_installing_other_payloads() {
    let temp = Temp::new();
    let zip_path = temp.0.join("Brawlback-1.2.3-windows-x86_64-complete.zip");
    archive(
        &zip_path,
        &[
            ("Brawlback Client/Brawlback Client.exe", b"client"),
            ("Brawlback Client/GameConfigs/README.md", b"readme"),
            ("Brawlback Client/Dolphin/Dolphin.exe", b"dolphin"),
            ("Brawlback Client/Dolphin/Sys/placeholder", b"sys"),
            (
                "Brawlback Client/Dolphin/User/Launcher/Project+ Netplay Launcher.dol",
                b"dol",
            ),
        ],
    );
    let unpacked = temp.0.join("unpacked");
    extract_package(&zip_path, &unpacked, "Brawlback Client").unwrap();
    validate_package(
        &unpacked.join("Brawlback Client/Dolphin"),
        Platform::Windows,
    )
    .unwrap();
}
