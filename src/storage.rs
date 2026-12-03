use crate::history::History;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const DATA_DIRECTORY: &str = "RustClipboardTool";
const DATA_FILE: &str = "history.dat";
const LEGACY_DATA_FILE: &str = "history.json";
const SECURE_MAGIC: &[u8] = b"RCH1";

pub fn load() -> History {
    #[cfg(windows)]
    {
        let path = data_path();
        if path.exists() {
            if let Ok(history) = load_secure(&path) {
                return history;
            }
            let backup = backup_path(&path);
            if let Ok(history) = load_secure(&backup) {
                return history;
            }
        }
        let legacy = legacy_data_path();
        if legacy.exists() {
            if let Ok(history) = read_json(&legacy) {
                if save_secure(&path, &history).is_ok() {
                    let _ = fs::remove_file(legacy);
                }
                return history;
            }
        }
        History::default()
    }
    #[cfg(not(windows))]
    {
        load_from(&data_path())
    }
}

pub fn save(history: &History) -> io::Result<()> {
    #[cfg(windows)]
    {
        save_secure(&data_path(), history)
    }
    #[cfg(not(windows))]
    {
        save_to(&data_path(), history)
    }
}

pub fn data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RUST_CLIPBOARD_TOOL_DATA") {
        return PathBuf::from(path);
    }
    data_directory().join(DATA_FILE)
}

pub fn legacy_data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RUST_CLIPBOARD_TOOL_DATA") {
        return PathBuf::from(path).with_extension("json");
    }
    data_directory().join(LEGACY_DATA_FILE)
}

pub fn read_json(path: &Path) -> io::Result<History> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > 32 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "历史文件超过 32 MiB 安全限制",
        ));
    }
    let data = fs::read(path)?;
    parse_json(&data)
}

#[cfg(any(not(windows), test))]
pub fn load_from(path: &Path) -> History {
    read_json(path).unwrap_or_default()
}

pub fn save_to(path: &Path, history: &History) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(history)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    write_atomic(path, &data, false)
}

#[cfg(windows)]
fn load_secure(path: &Path) -> io::Result<History> {
    let encrypted = fs::read(path)?;
    if !encrypted.starts_with(SECURE_MAGIC) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "加密历史文件格式无效",
        ));
    }
    let decrypted = secure::decrypt(&encrypted[SECURE_MAGIC.len()..])?;
    parse_json(&decrypted)
}

#[cfg(windows)]
fn save_secure(path: &Path, history: &History) -> io::Result<()> {
    let mut plaintext = serde_json::to_vec(history)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let encrypted = secure::encrypt(&plaintext);
    plaintext.fill(0);
    let encrypted = encrypted?;
    let mut output = Vec::with_capacity(SECURE_MAGIC.len() + encrypted.len());
    output.extend_from_slice(SECURE_MAGIC);
    output.extend_from_slice(&encrypted);
    write_atomic(path, &output, true)
}

fn parse_json(data: &[u8]) -> io::Result<History> {
    let mut history = serde_json::from_slice::<History>(data)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    history.normalize();
    Ok(history)
}

fn data_directory() -> PathBuf {
    if let Some(path) = std::env::var_os("APPDATA") {
        return PathBuf::from(path).join(DATA_DIRECTORY);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(DATA_DIRECTORY)
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("bak")
}

fn write_atomic(path: &Path, data: &[u8], keep_backup: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(data)?;
    file.sync_all()?;
    if keep_backup && path.exists() {
        fs::copy(path, backup_path(path))?;
    }
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(temporary, path)
}

#[cfg(windows)]
mod secure {
    use std::ffi::c_void;
    use std::io;
    use std::mem::zeroed;
    use std::ptr::{null, null_mut};
    use std::slice;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub fn encrypt(data: &[u8]) -> io::Result<Vec<u8>> {
        transform(data, true)
    }

    pub fn decrypt(data: &[u8]) -> io::Result<Vec<u8>> {
        transform(data, false)
    }

    fn transform(data: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
        if data.len() > u32::MAX as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "历史数据超过 DPAPI 大小限制",
            ));
        }
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output: CRYPT_INTEGER_BLOB = unsafe { zeroed() };
        let result = unsafe {
            if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null_mut(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null_mut(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        if output.pbData.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "DPAPI 返回了空数据",
            ));
        }
        let bytes =
            unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        unsafe {
            LocalFree(output.pbData as *mut c_void);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_directory(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "rust-clipboard-tool-{name}-{}-{unique}",
            std::process::id()
        ))
    }

    #[test]
    fn history_round_trips_through_storage() {
        let directory = temporary_directory("roundtrip");
        let path = directory.join("history.json");
        let mut history = History::default();
        history.record("保存一条中文记录", 42);
        save_to(&path, &history).unwrap();
        let loaded = load_from(&path);
        assert_eq!(loaded.entries(), history.entries());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_storage_falls_back_to_empty_history() {
        let directory = temporary_directory("invalid");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        fs::write(&path, b"not-json").unwrap();
        assert!(load_from(&path).entries().is_empty());
        assert!(read_json(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn failed_import_does_not_replace_existing_file() {
        let directory = temporary_directory("replace");
        let path = directory.join("history.json");
        let mut history = History::default();
        history.record("原数据", 1);
        save_to(&path, &history).unwrap();
        let mut imported = History::default();
        imported.record("新数据", 2);
        save_to(&path, &imported).unwrap();
        let loaded = read_json(&path).unwrap();
        assert_eq!(loaded.entries()[0].text, "新数据");
        fs::remove_dir_all(directory).unwrap();
    }
}
