use crate::history::History;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const DATA_DIRECTORY: &str = "RustClipboardTool";
const DATA_FILE: &str = "history.json";

pub fn load() -> History {
    load_from(&data_path())
}

pub fn save(history: &History) -> io::Result<()> {
    save_to(&data_path(), history)
}

pub fn data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RUST_CLIPBOARD_TOOL_DATA") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("APPDATA") {
        return PathBuf::from(path).join(DATA_DIRECTORY).join(DATA_FILE);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(DATA_DIRECTORY)
        .join(DATA_FILE)
}

pub fn load_from(path: &Path) -> History {
    let mut history = fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<History>(&data).ok())
        .unwrap_or_default();
    history.normalize();
    history
}

pub fn save_to(path: &Path, history: &History) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec_pretty(history)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let temporary = path.with_extension("json.tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(&data)?;
    file.sync_all()?;
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn history_round_trips_through_storage() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir()
            .join(format!(
                "rust-clipboard-tool-{}-{unique}",
                std::process::id()
            ))
            .join("history.json");
        let mut history = History::default();
        history.record("保存一条中文记录", 42);
        save_to(&path, &history).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.entries(), history.entries());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn invalid_storage_falls_back_to_empty_history() {
        let path = std::env::temp_dir().join(format!(
            "rust-clipboard-tool-invalid-{}",
            std::process::id()
        ));
        fs::write(&path, b"not-json").unwrap();
        assert!(load_from(&path).entries().is_empty());
        fs::remove_file(path).unwrap();
    }
}
