use std::mem::zeroed;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

pub fn open_history(hwnd: HWND) -> Option<PathBuf> {
    choose_file(hwnd, false)
}

pub fn save_history(hwnd: HWND) -> Option<PathBuf> {
    choose_file(hwnd, true)
}

fn choose_file(hwnd: HWND, save: bool) -> Option<PathBuf> {
    unsafe {
        let mut file = vec![0u16; 32768];
        if save {
            let default_name = wide("clipboard-history.json");
            file[..default_name.len()].copy_from_slice(&default_name);
        }
        let filter = wide_filter();
        let title = wide(if save {
            "导出剪贴板历史"
        } else {
            "导入剪贴板历史"
        });
        let extension = wide("json");
        let mut dialog: OPENFILENAMEW = zeroed();
        dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = hwnd;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.nFilterIndex = 1;
        dialog.lpstrFile = file.as_mut_ptr();
        dialog.nMaxFile = file.len() as u32;
        dialog.lpstrTitle = title.as_ptr();
        dialog.lpstrDefExt = extension.as_ptr();
        dialog.Flags = OFN_EXPLORER
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            };
        let accepted = if save {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        };
        if accepted == 0 {
            return None;
        }
        let length = file
            .iter()
            .position(|character| *character == 0)
            .unwrap_or(file.len());
        Some(PathBuf::from(String::from_utf16_lossy(&file[..length])))
    }
}

fn wide_filter() -> Vec<u16> {
    "JSON 文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
