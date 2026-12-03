use crate::clipboard;
use crate::history::{History, MAX_ENTRIES};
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
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SetActiveWindow, SetFocus, UnregisterHotKey, MOD_CONTROL, MOD_SHIFT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{HMENU, *};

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
const ID_TRAY_TOGGLE: u32 = 2001;
const ID_TRAY_CLEAR: u32 = 2002;
const ID_TRAY_EXIT: u32 = 2003;

struct Controls {
    search: HWND,
    list: HWND,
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
    controls: Controls,
    history: History,
    visible_ids: Vec<u64>,
    tray_added: bool,
    hotkey_registered: bool,
}

impl App {
    fn new() -> Self {
        Self {
            hwnd: null_mut(),
            controls: Controls::default(),
            history: storage::load(),
            visible_ids: Vec::new(),
            tray_added: false,
            hotkey_registered: false,
        }
    }

    unsafe fn initialize(&mut self) -> bool {
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return false;
        }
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
        self.controls.copy = create_child(
            "BUTTON",
            "复制",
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
        let prompt = wide("输入关键字筛选历史");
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
        self.layout();
        self.refresh();
        true
    }

    unsafe fn clipboard_updated(&mut self) {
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
            self.set_status("记录已加入内存，但保存到磁盘失败");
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
                (entry.id, format!("{prefix}{}", preview(&entry.text)))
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
        let status = if self.hotkey_registered {
            format!(
                "共 {} 条，显示 {} 条，固定 {} 条  |  Ctrl+Shift+V 呼出，双击重新复制",
                self.history.entries().len(),
                rows.len(),
                self.history.pinned_count()
            )
        } else {
            "全局热键注册失败，请通过托盘图标打开窗口".to_string()
        };
        self.set_status(&status);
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

    unsafe fn show_main_window(&mut self) {
        self.refresh();
        ShowWindow(self.hwnd, SW_SHOW);
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
        SetActiveWindow(self.hwnd);
        SetFocus(self.controls.search);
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
        let tip = wide("Rust 剪贴板历史 - Ctrl+Shift+V");
        let length = tip.len().saturating_sub(1).min(data.szTip.len() - 1);
        data.szTip[..length].copy_from_slice(&tip[..length]);
        self.tray_added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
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

    unsafe fn command(&mut self, id: u32, notification: u32) {
        match id {
            ID_SEARCH if notification == EN_CHANGE => self.refresh(),
            ID_LIST if notification == LBN_DBLCLK => self.copy_selected(),
            ID_COPY => self.copy_selected(),
            ID_PIN => self.toggle_pin(),
            ID_DELETE => self.delete_selected(),
            ID_CLEAR | ID_TRAY_CLEAR => self.clear_unpinned(),
            ID_HIDE => {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            ID_TRAY_TOGGLE => self.toggle_main_window(),
            ID_TRAY_EXIT => {
                DestroyWindow(self.hwnd);
            }
            _ => {}
        }
    }

    unsafe fn layout(&self) {
        if self.controls.list.is_null() {
            return;
        }
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let width = (rect.right - rect.left).max(540);
        let height = (rect.bottom - rect.top).max(330);
        let margin = 12;
        let gap = 8;
        let search_height = 28;
        let button_height = 32;
        let status_height = 22;
        let buttons_y = height - margin - status_height - gap - button_height;
        let list_y = margin + search_height + gap;
        let list_height = (buttons_y - gap - list_y).max(60);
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
        let buttons = [
            self.controls.copy,
            self.controls.pin,
            self.controls.delete,
            self.controls.clear,
            self.controls.hide,
        ];
        let widths = [72, 104, 72, 112, 112];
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
            760,
            500,
            null_mut(),
            null_mut(),
            instance,
            app_pointer,
        );
        if hwnd.is_null() {
            UnregisterClassW(class_name.as_ptr(), instance);
            CloseHandle(mutex);
            return Err(format!(
                "无法创建主窗口：{}",
                std::io::Error::last_os_error()
            ));
        }
        let mut message: MSG = zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result == 0 || result == -1 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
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
                (*info).ptMinTrackSize.x = 580;
                (*info).ptMinTrackSize.y = 380;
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

fn preview(text: &str) -> String {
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

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
