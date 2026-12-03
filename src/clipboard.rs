use std::ptr;
use std::slice;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};

const CF_UNICODETEXT: u32 = 13;

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

pub fn read_text(hwnd: HWND) -> Option<String> {
    let _guard = open(hwnd)?;
    unsafe {
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            return None;
        }
        let pointer = GlobalLock(handle) as *const u16;
        if pointer.is_null() {
            return None;
        }
        let capacity = GlobalSize(handle) / 2;
        let mut length = 0;
        while length < capacity && *pointer.add(length) != 0 {
            length += 1;
        }
        let text = String::from_utf16_lossy(slice::from_raw_parts(pointer, length));
        GlobalUnlock(handle);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

pub fn write_text(hwnd: HWND, text: &str) -> Result<(), String> {
    let _guard = open(hwnd).ok_or_else(|| "无法打开剪贴板，请稍后重试".to_string())?;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if memory.is_null() {
            return Err("无法分配剪贴板内存".to_string());
        }
        let pointer = GlobalLock(memory) as *mut u16;
        if pointer.is_null() {
            GlobalFree(memory);
            return Err("无法锁定剪贴板内存".to_string());
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), pointer, wide.len());
        GlobalUnlock(memory);
        if EmptyClipboard() == 0 {
            GlobalFree(memory);
            return Err(format!(
                "无法清空剪贴板：{}",
                std::io::Error::last_os_error()
            ));
        }
        if SetClipboardData(CF_UNICODETEXT, memory).is_null() {
            let error = std::io::Error::last_os_error();
            GlobalFree(memory);
            return Err(format!("无法写入剪贴板：{error}"));
        }
    }
    Ok(())
}

fn open(hwnd: HWND) -> Option<ClipboardGuard> {
    for attempt in 0..3 {
        if unsafe { OpenClipboard(hwnd) } != 0 {
            return Some(ClipboardGuard);
        }
        if attempt < 2 {
            thread::sleep(Duration::from_millis(15));
        }
    }
    None
}
