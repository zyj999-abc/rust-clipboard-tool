use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "RustClipboardTool";

struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

pub fn is_enabled() -> bool {
    unsafe {
        let Ok(key) = open_key(KEY_QUERY_VALUE) else {
            return false;
        };
        let value = wide(VALUE_NAME);
        let mut size = 0;
        RegQueryValueExW(
            key.0,
            value.as_ptr(),
            null(),
            null_mut(),
            null_mut(),
            &mut size,
        ) == ERROR_SUCCESS
            && size > 0
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let key = open_key(KEY_SET_VALUE)?;
        let value = wide(VALUE_NAME);
        let result = if enabled {
            let executable = current_executable()?;
            let command = wide(&format!("\"{executable}\""));
            RegSetValueExW(
                key.0,
                value.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr() as *const u8,
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key.0, value.as_ptr())
        };
        if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
            Ok(())
        } else {
            Err(format!("无法更新开机启动设置，系统错误码：{result}"))
        }
    }
}

unsafe fn open_key(access: u32) -> Result<RegistryKey, String> {
    let subkey = wide(RUN_KEY);
    let mut handle: HKEY = null_mut();
    let result = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        subkey.as_ptr(),
        0,
        null(),
        0,
        access,
        null(),
        &mut handle,
        null_mut(),
    );
    if result == ERROR_SUCCESS {
        Ok(RegistryKey(handle))
    } else {
        Err(format!("无法访问启动项注册表，系统错误码：{result}"))
    }
}

fn current_executable() -> Result<String, String> {
    unsafe {
        let mut buffer = vec![0u16; 32768];
        let length = GetModuleFileNameW(null_mut(), buffer.as_mut_ptr(), buffer.len() as u32);
        if length == 0 || length as usize >= buffer.len() {
            return Err("无法获取当前程序路径".to_string());
        }
        Ok(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
