use crate::clipboard;
use crate::dialogs;
use crate::history::{History, MAX_ENTRIES};
use crate::startup;
use crate::storage;
use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::SS_LEFT;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SetActiveWindow, SetFocus, UnregisterHotKey, MOD_CONTROL, MOD_SHIFT, VK_ESCAPE,
    VK_F1, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WINDOW_CLASS: &str = "RustClipboardToolMainWindow";
const WINDOW_TITLE: &str = "Rust 剪贴板历史";
const HOTKEY_ID: i32 = 1;
const TRAY_ID: u32 = 1;
const TRAY_MESSAGE: u32 = WM_APP + 1;

const ID_SEARCH: u32 = 1001;
const ID_LIST: u32 = 1002;
const ID_COPY: u32 = 1003;
const ID_PIN: u32 = 1004;
const ID_DELETE: u32 = 1005;
const ID_CLEAR: u32 = 1006;
const ID_HIDE: u32 = 1007;
const ID_STATUS: u32 = 1008;
const ID_PREVIEW: u32 = 1009;
const ID_TRAY_TOGGLE: u32 = 2001;
const ID_TRAY_CLEAR: u32 = 2002;
const ID_TRAY_EXIT: u32 = 2003;
const ID_TRAY_PAUSE: u32 = 2004;
const ID_MENU_IMPORT: u32 = 3001;
const ID_MENU_EXPORT: u32 = 3002;
const ID_MENU_PAUSE: u32 = 3003;
const ID_MENU_STARTUP: u32 = 3004;
const ID_MENU_HELP: u32 = 3005;
const ID_FOCUS_SEARCH: u32 = 4001;

struct Controls {
    search: HWND,
    list: HWND,
    preview: HWND,
    copy: HWND,
    pin: HWND,
    delete: HWND,
    clear: HWND,
    hide: HWND,
    status: HWND,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            search: null_mut(),
            list: null_mut(),
            preview: null_mut(),
            copy: null_mut(),
            pin: null_mut(),
            delete: null_mut(),
            clear: null_mut(),
            hide: null_mut(),
            status: null_mut(),
        }
    }
}

struct App {
    hwnd: HWND,
    menu: HMENU,
    controls: Controls,
    history: History,
    visible_ids: Vec<u64>,
    tray_added: bool,
    hotkey_registered: bool,
    paused: bool,
    startup_enabled: bool,
}

impl App {
    fn new() -> Self {
        Self {
            hwnd: null_mut(),
            menu: null_mut(),
            controls: Controls::default(),
            history: storage::load(),
            visible_ids: Vec::new(),
            tray_added: false,
            hotkey_registered: false,
            paused: false,
            startup_enabled: false,
        }
    }

    unsafe fn initialize(&mut self) -> bool {
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return false;
        }
        self.menu = GetMenu(self.hwnd);
        self.startup_enabled = startup::is_enabled();
        self.controls.search = create_child(
            "EDIT",
            "",
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
            WS_EX_CLIENTEDGE,
            ID_SEARCH,
            self.hwnd,
            instance,
        );
        self.controls.list = create_child(
            "LISTBOX",
            "",
            WS_TABSTOP | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
            WS_EX_CLIENTEDGE,
            ID_LIST,
            self.hwnd,
            instance,
        );
        self.controls.preview = create_child(
            "EDIT",
            "",
            WS_TABSTOP
                | WS_VSCROLL
                | ES_MULTILINE as u32
                | ES_READONLY as u32
                | ES_AUTOVSCROLL as u32,
            WS_EX_CLIENTEDGE,
            ID_PREVIEW,
            self.hwnd,
            instance,
        );
        self.controls.copy = create_child(
            "BUTTON",
            "复制 (Ctrl+Enter)",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            ID_COPY,
            self.hwnd,
            instance,
        );
        self.controls.pin = create_child(
            "BUTTON",
            "固定 / 取消",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            ID_PIN,
            self.hwnd,
            instance,
        );
        self.controls.delete = create_child(
            "BUTTON",
            "删除",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            ID_DELETE,
            self.hwnd,
            instance,
        );
        self.controls.clear = create_child(
            "BUTTON",
            "清空未固定",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            ID_CLEAR,
            self.hwnd,
            instance,
        );
        self.controls.hide = create_child(
            "BUTTON",
            "隐藏到托盘",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            ID_HIDE,
            self.hwnd,
            instance,
        );
        self.controls.status =
            create_child("STATIC", "", SS_LEFT, 0, ID_STATUS, self.hwnd, instance);
        let handles = [
            self.controls.search,
            self.controls.list,
            self.controls.preview,
            self.controls.copy,
            self.controls.pin,
            self.controls.delete,
            self.controls.clear,
            self.controls.hide,
            self.controls.status,
        ];
        if handles.iter().any(|handle| handle.is_null()) {
            return false;
        }
        let font = GetStockObject(DEFAULT_GUI_FONT);
        for handle in handles {
            SendMessageW(handle, WM_SETFONT, font as usize, 1);
        }
        let prompt = wide("输入关键字筛选历史（Ctrl+F）");
        SendMessageW(self.controls.search, 0x1501, 1, prompt.as_ptr() as isize);
        self.add_tray_icon();
        self.hotkey_registered =
            RegisterHotKey(self.hwnd, HOTKEY_ID, MOD_CONTROL | MOD_SHIFT, 'V' as u32) != 0;
        if AddClipboardFormatListener(self.hwnd) == 0 {
            self.set_status("剪贴板监听启动失败，请重新启动程序");
            return false;
        }
        if let Some(text) = clipboard::read_text(self.hwnd) {
            self.history.record(&text, now_millis());
            let _ = storage::save(&self.history);
        }
        self.refresh_menu_state();
        self.layout();
        self.refresh();
        true
    }

    unsafe fn clipboard_updated(&mut self) {
        if self.paused {
            return;
        }
        let Some(text) = clipboard::read_text(self.hwnd) else {
            return;
        };
        if !self.history.record(&text, now_millis()) {
            if self.history.entries().len() >= MAX_ENTRIES
                && self.history.entries().iter().all(|entry| entry.pinned)
            {
                self.set_status("固定记录已满，新记录未保存");
            }
            return;
        }
        let saved = storage::save(&self.history).is_ok();
        self.refresh();
        if !saved {
            self.set_status("记录已加入内存，但加密保存失败");
        }
    }

    unsafe fn refresh(&mut self) {
        if self.controls.list.is_null() {
            return;
        }
        let selected = self.selected_id();
        let query = window_text(self.controls.search);
        let rows: Vec<(u64, String)> = self
            .history
            .filtered(&query)
            .into_iter()
            .map(|entry| {
                let prefix = if entry.pinned { "[固定] " } else { "" };
                (entry.id, format!("{prefix}{}", list_preview(&entry.text)))
            })
            .collect();
        self.visible_ids = rows.iter().map(|row| row.0).collect();
        SendMessageW(self.controls.list, LB_RESETCONTENT, 0, 0);
        let mut selection = 0;
        for (index, (id, text)) in rows.iter().enumerate() {
            let text = wide(text);
            SendMessageW(self.controls.list, LB_ADDSTRING, 0, text.as_ptr() as isize);
            if Some(*id) == selected {
                selection = index;
            }
        }
        if !rows.is_empty() {
            SendMessageW(self.controls.list, LB_SETCURSEL, selection, 0);
        }
        self.update_preview();
        let status = if self.paused {
            format!(
                "记录已暂停  |  共 {} 条，显示 {} 条  |  通过“操作”菜单恢复",
                self.history.entries().len(),
                rows.len()
            )
        } else if self.hotkey_registered {
            format!(
                "共 {} 条，显示 {} 条，固定 {} 条  |  DPAPI 加密存储  |  F1 查看快捷键",
                self.history.entries().len(),
                rows.len(),
                self.history.pinned_count()
            )
        } else {
            "全局热键注册失败，请通过托盘图标打开窗口".to_string()
        };
        self.set_status(&status);
    }

    unsafe fn update_preview(&self) {
        if self.controls.preview.is_null() {
            return;
        }
        let text = self
            .selected_id()
            .and_then(|id| self.history.entry(id))
            .map(|entry| normalize_newlines(&entry.text))
            .unwrap_or_default();
        let text = wide(&text);
        SetWindowTextW(self.controls.preview, text.as_ptr());
    }

    unsafe fn selected_id(&self) -> Option<u64> {
        if self.controls.list.is_null() {
            return None;
        }
        let index = SendMessageW(self.controls.list, LB_GETCURSEL, 0, 0);
        if index < 0 {
            None
        } else {
            self.visible_ids.get(index as usize).copied()
        }
    }

    unsafe fn copy_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            self.set_status("请先选择一条记录");
            return;
        };
        let Some(text) = self.history.entry(id).map(|entry| entry.text.clone()) else {
            return;
        };
        if let Err(error) = clipboard::write_text(self.hwnd, &text) {
            self.set_status(&error);
            return;
        }
        self.history.record(&text, now_millis());
        let saved = storage::save(&self.history).is_ok();
        self.refresh();
        self.set_status(if saved {
            "已复制到剪贴板"
        } else {
            "已复制，但历史保存失败"
        });
    }

    unsafe fn toggle_pin(&mut self) {
        let Some(id) = self.selected_id() else {
            self.set_status("请先选择一条记录");
            return;
        };
        let Some(pinned) = self.history.toggle_pin(id) else {
            return;
        };
        let saved = storage::save(&self.history).is_ok();
        self.refresh();
        self.set_status(if !saved {
            "操作已完成，但保存失败"
        } else if pinned {
            "记录已固定"
        } else {
            "记录已取消固定"
        });
    }

    unsafe fn delete_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            self.set_status("请先选择一条记录");
            return;
        };
        self.history.remove(id);
        let saved = storage::save(&self.history).is_ok();
        self.refresh();
        self.set_status(if saved {
            "记录已删除"
        } else {
            "已删除，但保存失败"
        });
    }

    unsafe fn clear_unpinned(&mut self) {
        let count = self.history.entries().len() - self.history.pinned_count();
        if count == 0 {
            self.set_status("没有可清空的未固定记录");
            return;
        }
        let message = wide(&format!(
            "确定清空 {count} 条未固定记录吗？固定记录会保留。"
        ));
        let title = wide("清空历史");
        if MessageBoxW(
            self.hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        ) != IDYES
        {
            return;
        }
        self.history.clear_unpinned();
        let saved = storage::save(&self.history).is_ok();
        self.refresh();
        self.set_status(if saved {
            "未固定记录已清空"
        } else {
            "已清空，但保存失败"
        });
    }

    unsafe fn import_history(&mut self) {
        let Some(path) = dialogs::open_history(self.hwnd) else {
            return;
        };
        match storage::read_json(&path) {
            Ok(imported) => {
                let (added, merged) = self.history.merge(&imported);
                let saved = storage::save(&self.history).is_ok();
                self.refresh();
                self.set_status(&format!(
                    "导入完成：新增 {added} 条，合并 {merged} 条{}",
                    if saved { "" } else { "，但保存失败" }
                ));
            }
            Err(error) => {
                self.show_message(
                    "导入失败",
                    &format!("无法读取所选 JSON 历史文件：{error}"),
                    MB_ICONERROR,
                );
            }
        }
    }

    unsafe fn export_history(&mut self) {
        if self.history.entries().is_empty() {
            self.set_status("没有可导出的历史记录");
            return;
        }
        let warning = wide("导出的 JSON 文件包含明文剪贴板内容，请妥善保管。是否继续？");
        let title = wide("导出明文历史");
        if MessageBoxW(
            self.hwnd,
            warning.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONINFORMATION,
        ) != IDYES
        {
            return;
        }
        let Some(path) = dialogs::save_history(self.hwnd) else {
            return;
        };
        match storage::save_to(&path, &self.history) {
            Ok(()) => self.set_status(&format!(
                "已导出 {} 条记录到 {}",
                self.history.entries().len(),
                path.display()
            )),
            Err(error) => self.show_message(
                "导出失败",
                &format!("无法写入所选文件：{error}"),
                MB_ICONERROR,
            ),
        }
    }

    unsafe fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.refresh_menu_state();
        self.update_tray_tip();
        self.update_window_title();
        self.refresh();
        self.set_status(if self.paused {
            "已暂停记录；现有历史仍可搜索和复制"
        } else {
            "已恢复剪贴板记录"
        });
    }

    unsafe fn toggle_startup(&mut self) {
        let enabled = !self.startup_enabled;
        match startup::set_enabled(enabled) {
            Ok(()) => {
                self.startup_enabled = enabled;
                self.refresh_menu_state();
                self.set_status(if enabled {
                    "已设为当前用户登录 Windows 时启动"
                } else {
                    "已取消开机启动"
                });
            }
            Err(error) => self.show_message("设置失败", &error, MB_ICONERROR),
        }
    }

    unsafe fn focus_search(&self) {
        SetFocus(self.controls.search);
        SendMessageW(self.controls.search, EM_SETSEL, 0, -1);
    }

    unsafe fn show_help(&self) {
        self.show_message(
            "快捷键与隐私",
            "Ctrl+Shift+V：全局呼出 / 隐藏\nCtrl+F：搜索\nCtrl+Enter：复制所选记录\nCtrl+P：固定 / 取消固定\nCtrl+D：删除所选记录\nCtrl+I / Ctrl+E：导入 / 导出\nEsc：隐藏到托盘\nF1：显示本帮助\n\n本地历史使用当前 Windows 用户的 DPAPI 加密；导出的 JSON 文件为明文。暂停状态仅在本次运行期间生效。",
            MB_ICONINFORMATION,
        );
    }

    unsafe fn show_message(&self, title: &str, message: &str, icon: u32) {
        let title = wide(title);
        let message = wide(message);
        MessageBoxW(
            self.hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_TASKMODAL | icon,
        );
    }

    unsafe fn show_main_window(&mut self) {
        self.refresh();
        ShowWindow(self.hwnd, SW_SHOW);
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
        SetActiveWindow(self.hwnd);
        self.focus_search();
    }

    unsafe fn toggle_main_window(&mut self) {
        if IsWindowVisible(self.hwnd) != 0 {
            ShowWindow(self.hwnd, SW_HIDE);
        } else {
            self.show_main_window();
        }
    }

    unsafe fn add_tray_icon(&mut self) {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY_MESSAGE;
        data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        set_tray_tip(&mut data, self.paused);
        self.tray_added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
    }

    unsafe fn update_tray_tip(&self) {
        if !self.tray_added {
            return;
        }
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        data.uFlags = NIF_TIP;
        set_tray_tip(&mut data, self.paused);
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }

    unsafe fn remove_tray_icon(&mut self) {
        if !self.tray_added {
            return;
        }
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        Shell_NotifyIconW(NIM_DELETE, &data);
        self.tray_added = false;
    }

    unsafe fn tray_message(&mut self, message: u32) {
        match message {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => self.show_main_window(),
            WM_RBUTTONUP | WM_CONTEXTMENU => self.show_tray_menu(),
            _ => {}
        }
    }

    unsafe fn show_tray_menu(&mut self) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        append_menu(menu, ID_TRAY_TOGGLE, "显示 / 隐藏");
        append_menu(
            menu,
            ID_TRAY_PAUSE,
            if self.paused {
                "恢复记录"
            } else {
                "暂停记录"
            },
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        append_menu(menu, ID_TRAY_CLEAR, "清空未固定记录");
        append_menu(menu, ID_TRAY_EXIT, "退出");
        let mut point: POINT = zeroed();
        GetCursorPos(&mut point);
        SetForegroundWindow(self.hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            self.hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        if command > 0 {
            self.command(command as u32, 0);
        }
    }

    unsafe fn refresh_menu_state(&self) {
        if self.menu.is_null() {
            return;
        }
        let pause_text = wide(if self.paused {
            "恢复记录(&R)"
        } else {
            "暂停记录(&P)"
        });
        ModifyMenuW(
            self.menu,
            ID_MENU_PAUSE,
            MF_BYCOMMAND | MF_STRING,
            ID_MENU_PAUSE as usize,
            pause_text.as_ptr(),
        );
        CheckMenuItem(
            self.menu,
            ID_MENU_STARTUP,
            MF_BYCOMMAND
                | if self.startup_enabled {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
        );
        DrawMenuBar(self.hwnd);
    }

    unsafe fn update_window_title(&self) {
        let title = wide(if self.paused {
            "Rust 剪贴板历史 [已暂停]"
        } else {
            WINDOW_TITLE
        });
        SetWindowTextW(self.hwnd, title.as_ptr());
    }

    unsafe fn command(&mut self, id: u32, notification: u32) {
        match id {
            ID_SEARCH if notification == EN_CHANGE => self.refresh(),
            ID_LIST if notification == LBN_DBLCLK => self.copy_selected(),
            ID_LIST if notification == LBN_SELCHANGE => self.update_preview(),
            ID_COPY => self.copy_selected(),
            ID_PIN => self.toggle_pin(),
            ID_DELETE => self.delete_selected(),
            ID_CLEAR | ID_TRAY_CLEAR => self.clear_unpinned(),
            ID_HIDE => {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            ID_TRAY_TOGGLE => self.toggle_main_window(),
            ID_MENU_IMPORT => self.import_history(),
            ID_MENU_EXPORT => self.export_history(),
            ID_MENU_PAUSE | ID_TRAY_PAUSE => self.toggle_pause(),
            ID_MENU_STARTUP => self.toggle_startup(),
            ID_MENU_HELP => self.show_help(),
            ID_FOCUS_SEARCH => self.focus_search(),
            ID_TRAY_EXIT => {
                DestroyWindow(self.hwnd);
            }
            _ => {}
        }
    }

    unsafe fn layout(&self) {
        if self.controls.list.is_null() || self.controls.preview.is_null() {
            return;
        }
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let width = (rect.right - rect.left).max(620);
        let height = (rect.bottom - rect.top).max(450);
        let margin = 12;
        let gap = 8;
        let search_height = 28;
        let button_height = 32;
        let status_height = 22;
        let buttons_y = height - margin - status_height - gap - button_height;
        let list_y = margin + search_height + gap;
        let available_height = (buttons_y - gap * 2 - list_y).max(150);
        let list_height = (available_height * 55 / 100).max(70);
        let preview_y = list_y + list_height + gap;
        let preview_height = (buttons_y - gap - preview_y).max(60);
        MoveWindow(
            self.controls.search,
            margin,
            margin,
            width - margin * 2,
            search_height,
            1,
        );
        MoveWindow(
            self.controls.list,
            margin,
            list_y,
            width - margin * 2,
            list_height,
            1,
        );
        MoveWindow(
            self.controls.preview,
            margin,
            preview_y,
            width - margin * 2,
            preview_height,
            1,
        );
        let buttons = [
            self.controls.copy,
            self.controls.pin,
            self.controls.delete,
            self.controls.clear,
            self.controls.hide,
        ];
        let widths = [148, 104, 72, 112, 112];
        let total_width: i32 = widths.iter().sum::<i32>() + gap * 4;
        let mut x = ((width - total_width) / 2).max(margin);
        for (handle, button_width) in buttons.into_iter().zip(widths) {
            MoveWindow(handle, x, buttons_y, button_width, button_height, 1);
            x += button_width + gap;
        }
        MoveWindow(
            self.controls.status,
            margin,
            height - margin - status_height,
            width - margin * 2,
            status_height,
            1,
        );
    }

    unsafe fn set_status(&self, text: &str) {
        if !self.controls.status.is_null() {
            let text = wide(text);
            SetWindowTextW(self.controls.status, text.as_ptr());
        }
    }

    unsafe fn shutdown(&mut self) {
        RemoveClipboardFormatListener(self.hwnd);
        if self.hotkey_registered {
            UnregisterHotKey(self.hwnd, HOTKEY_ID);
        }
        self.remove_tray_icon();
        let _ = storage::save(&self.history);
    }
}

pub fn run() -> Result<(), String> {
    unsafe {
        let mutex_name = wide("Local\\RustClipboardToolSingleInstance");
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return Err(format!(
                "无法创建程序互斥体：{}",
                std::io::Error::last_os_error()
            ));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return Err("程序已经在运行，请通过托盘图标或 Ctrl+Shift+V 打开。".to_string());
        }
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            CloseHandle(mutex);
            return Err("无法获取程序实例".to_string());
        }
        let class_name = wide(WINDOW_CLASS);
        let icon = LoadIconW(null_mut(), IDI_APPLICATION);
        let mut class: WNDCLASSEXW = zeroed();
        class.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        class.style = CS_HREDRAW | CS_VREDRAW;
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.hIcon = icon;
        class.hIconSm = icon;
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.lpszClassName = class_name.as_ptr();
        if RegisterClassExW(&class) == 0 {
            CloseHandle(mutex);
            return Err(format!(
                "无法注册窗口类：{}",
                std::io::Error::last_os_error()
            ));
        }
        let menu = create_main_menu();
        if menu.is_null() {
            UnregisterClassW(class_name.as_ptr(), instance);
            CloseHandle(mutex);
            return Err("无法创建主菜单".to_string());
        }
        let app = Box::new(App::new());
        let app_pointer = &*app as *const App as *mut c_void;
        let title = wide(WINDOW_TITLE);
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            840,
            600,
            null_mut(),
            menu,
            instance,
            app_pointer,
        );
        if hwnd.is_null() {
            DestroyMenu(menu);
            UnregisterClassW(class_name.as_ptr(), instance);
            CloseHandle(mutex);
            return Err(format!(
                "无法创建主窗口：{}",
                std::io::Error::last_os_error()
            ));
        }
        let accelerators = create_accelerators();
        let mut message: MSG = zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result == 0 || result == -1 {
                break;
            }
            if !accelerators.is_null()
                && IsWindowVisible(hwnd) != 0
                && TranslateAcceleratorW(hwnd, accelerators, &message) != 0
            {
                continue;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if !accelerators.is_null() {
            DestroyAcceleratorTable(accelerators);
        }
        UnregisterClassW(class_name.as_ptr(), instance);
        CloseHandle(mutex);
        Ok(())
    }
}

pub fn show_error(message: &str) {
    unsafe {
        let message = wide(message);
        let title = wide(WINDOW_TITLE);
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = lparam as *const CREATESTRUCTW;
        if create.is_null() || (*create).lpCreateParams.is_null() {
            return 0;
        }
        let app = (*create).lpCreateParams as *mut App;
        (*app).hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app as isize);
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let app_pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if app_pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let app = &mut *app_pointer;
    match message {
        WM_CREATE => {
            if app.initialize() {
                0
            } else {
                -1
            }
        }
        WM_CLIPBOARDUPDATE => {
            app.clipboard_updated();
            0
        }
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            app.toggle_main_window();
            0
        }
        TRAY_MESSAGE => {
            app.tray_message(lparam as u32 & 0xffff);
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as u32;
            let notification = ((wparam >> 16) & 0xffff) as u32;
            app.command(id, notification);
            0
        }
        WM_SIZE => {
            app.layout();
            0
        }
        WM_GETMINMAXINFO => {
            let info = lparam as *mut MINMAXINFO;
            if !info.is_null() {
                (*info).ptMinTrackSize.x = 660;
                (*info).ptMinTrackSize.y = 500;
            }
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_DESTROY => {
            app.shutdown();
            PostQuitMessage(0);
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn create_main_menu() -> HMENU {
    let menu = CreateMenu();
    if menu.is_null() {
        return menu;
    }
    let file = CreatePopupMenu();
    append_menu(file, ID_MENU_IMPORT, "导入历史...\tCtrl+I");
    append_menu(file, ID_MENU_EXPORT, "导出历史...\tCtrl+E");
    AppendMenuW(file, MF_SEPARATOR, 0, null());
    append_menu(file, ID_HIDE, "隐藏到托盘\tEsc");
    append_menu(file, ID_TRAY_EXIT, "退出");
    append_popup(menu, file, "文件(&F)");

    let actions = CreatePopupMenu();
    append_menu(actions, ID_MENU_PAUSE, "暂停记录(&P)");
    append_menu(actions, ID_CLEAR, "清空未固定记录");
    append_popup(menu, actions, "操作(&O)");

    let settings = CreatePopupMenu();
    append_menu(settings, ID_MENU_STARTUP, "开机启动");
    append_popup(menu, settings, "设置(&S)");

    let help = CreatePopupMenu();
    append_menu(help, ID_MENU_HELP, "快捷键与隐私\tF1");
    append_popup(menu, help, "帮助(&H)");
    menu
}

unsafe fn create_accelerators() -> HACCEL {
    let entries = [
        accelerator(FVIRTKEY | FCONTROL, 'F' as u16, ID_FOCUS_SEARCH),
        accelerator(FVIRTKEY | FCONTROL, VK_RETURN, ID_COPY),
        accelerator(FVIRTKEY | FCONTROL, 'P' as u16, ID_PIN),
        accelerator(FVIRTKEY | FCONTROL, 'D' as u16, ID_DELETE),
        accelerator(FVIRTKEY | FCONTROL, 'I' as u16, ID_MENU_IMPORT),
        accelerator(FVIRTKEY | FCONTROL, 'E' as u16, ID_MENU_EXPORT),
        accelerator(FVIRTKEY, VK_ESCAPE, ID_HIDE),
        accelerator(FVIRTKEY, VK_F1, ID_MENU_HELP),
    ];
    CreateAcceleratorTableW(entries.as_ptr(), entries.len() as i32)
}

fn accelerator(virt: u8, key: u16, command: u32) -> ACCEL {
    ACCEL {
        fVirt: virt,
        key,
        cmd: command as u16,
    }
}

unsafe fn append_popup(parent: HMENU, popup: HMENU, text: &str) {
    let text = wide(text);
    AppendMenuW(parent, MF_POPUP, popup as usize, text.as_ptr());
}

unsafe fn create_child(
    class: &str,
    text: &str,
    style: u32,
    extended_style: u32,
    id: u32,
    parent: HWND,
    instance: HINSTANCE,
) -> HWND {
    let class = wide(class);
    let text = wide(text);
    CreateWindowExW(
        extended_style,
        class.as_ptr(),
        text.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        0,
        0,
        0,
        0,
        parent,
        id as usize as HMENU,
        instance,
        null(),
    )
}

unsafe fn append_menu(menu: HMENU, id: u32, text: &str) {
    let text = wide(text);
    AppendMenuW(menu, MF_STRING, id as usize, text.as_ptr());
}

fn window_text(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }
}

fn list_preview(text: &str) -> String {
    let flattened = text
        .replace("\r\n", " ↵ ")
        .replace(['\r', '\n'], " ↵ ")
        .replace('\t', " ⇥ ");
    let mut result: String = flattened.chars().take(180).collect();
    if flattened.chars().count() > 180 {
        result.push('…');
    }
    result
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
}

fn set_tray_tip(data: &mut NOTIFYICONDATAW, paused: bool) {
    let tip = wide(if paused {
        "Rust 剪贴板历史 [已暂停]"
    } else {
        "Rust 剪贴板历史 - Ctrl+Shift+V"
    });
    let length = tip.len().saturating_sub(1).min(data.szTip.len() - 1);
    data.szTip[..length].copy_from_slice(&tip[..length]);
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
