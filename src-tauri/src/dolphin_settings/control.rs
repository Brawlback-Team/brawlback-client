//! Dolphin settings: control file (client to running Dolphin).
//! Each game session gets its own control file. The client writes a change there with a new
//! sequence number, and Dolphin polls the file, applies the change and acknowledges it through its
//! status file. replace_shared_file is also used to edit GFX.ini.

use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use super::DolphinGraphicsSettings;
use crate::{write_file_atomic, DolphinControl};

/// Windows refuses to replace a file while the other process has it open for its brief read.
pub(super) fn replace_shared_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut result = write_file_atomic(path, contents);
    for _ in 0..10 {
        if result.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
        result = write_file_atomic(path, contents);
    }
    result
}

pub(super) fn write_dolphin_control(
    control: &DolphinControl,
    internal_resolution: u8,
) -> Result<(), String> {
    let sequence = control.sequence.fetch_add(1, Ordering::AcqRel) + 1;
    let encoded = serde_json::to_vec(&serde_json::json!({
        "schemaVersion": 1,
        "matchId": control.match_id,
        "sequence": sequence,
        "settings": DolphinGraphicsSettings { internal_resolution },
    }))
    .map_err(|error| error.to_string())?;
    replace_shared_file(&control.path, &encoded)
}

pub(crate) fn create_dolphin_control(
    ticket_dir: &Path,
    launch_name: &str,
    match_id: &str,
) -> Arc<DolphinControl> {
    let path = ticket_dir.join(format!("{launch_name}.control.json"));
    let _ = fs::remove_file(&path);
    Arc::new(DolphinControl {
        path,
        match_id: match_id.to_string(),
        sequence: AtomicU64::new(0),
    })
}
