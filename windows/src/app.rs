//! The Windows part: tray icon, right-click menu, detail popup, "Start with Windows".
//!
//! One UI thread runs a plain Win32 message loop. A worker thread reads the usage every 30 seconds
//! (the live check, when due, can take up to 10 seconds) and posts the result to a hidden window.

use claude_usage_bar::icon::{self, IconRow};
use claude_usage_bar::live::HttpLive;
use claude_usage_bar::present::{self, Ctx, Level, Line};
use claude_usage_bar::usage::{self, Paths, Reading};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_APP_DATA: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;
const WM_APP_MENU: u32 = WM_APP + 3;
const TICK_TIMER: usize = 1;
const READ_EVERY: Duration = Duration::from_secs(30);

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "ClaudeUsageBar";
const THEME_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

// Light mode popup: light background, dark text; orange and red for the forecast.
const BG: u32 = rgb(0xFF, 0xFF, 0xFF);
const BORDER: u32 = rgb(0xD0, 0xD0, 0xD0);
const TEXT: u32 = rgb(0x1F, 0x1F, 0x1F);
const SECONDARY: u32 = rgb(0x42, 0x42, 0x42);
const NOTE: u32 = rgb(0x6B, 0x6B, 0x6B);
const NO_DATA: u32 = rgb(0x8A, 0x8A, 0x8A);
const ORANGE: u32 = rgb(0xB8, 0x5C, 0x00);
const RED: u32 = rgb(0xC4, 0x2B, 0x1C);
const ACCENT: u32 = rgb(0x0F, 0x6C, 0xBD);
const TRACK: u32 = rgb(0xE3, 0xE3, 0xE3);

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

struct App {
    tray: Option<TrayIcon>,
    details_id: MenuId,
    quit_id: MenuId,
    used_item: CheckMenuItem,
    startup_item: CheckMenuItem,
    show_used: bool,
    reading: Option<Reading>,
    error: String,
    shared: Arc<Mutex<Option<Result<Reading, String>>>>,
    tray_rx: mpsc::Receiver<TrayIconEvent>,
    menu_rx: mpsc::Receiver<MenuEvent>,
    settings: Option<PathBuf>,
    last_icon: Vec<u8>,
    last_tip: String,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    // The popup keeps its own state, so its window procedure never needs APP (no re-entrant borrow).
    static POPUP: Cell<HWND> = const { Cell::new(null_mut()) };
    static POPUP_ANCHOR: Cell<POINT> = const { Cell::new(POINT { x: 0, y: 0 }) };
    static POPUP_LINES: RefCell<Vec<Line>> = const { RefCell::new(Vec::new()) };
}

pub fn run() {
    unsafe {
        // One copy only.
        let name = wide("Local\\ClaudeUsageBar.SingleInstance");
        let mutex = CreateMutexW(null(), 1, name.as_ptr());
        if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinst = GetModuleHandleW(null());
        let ctrl_class = wide("ClaudeUsageBarController");
        let popup_class = wide("ClaudeUsageBarPopup");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(ctrl_proc);
        wc.hInstance = hinst;
        wc.lpszClassName = ctrl_class.as_ptr();
        RegisterClassW(&wc);
        wc.lpfnWndProc = Some(popup_proc);
        wc.lpszClassName = popup_class.as_ptr();
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.style = CS_DROPSHADOW;
        RegisterClassW(&wc);

        // A hidden top-level window: it gets the worker's posts and theme-change broadcasts.
        let title = wide("Claude usage");
        let ctrl = CreateWindowExW(
            0,
            ctrl_class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if ctrl.is_null() {
            return;
        }
        let ctrl_raw = ctrl as isize;

        // Tray and menu events: queue them and wake the loop.
        let (tray_tx, tray_rx) = mpsc::channel();
        let tray_tx = Mutex::new(tray_tx);
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click { .. } | TrayIconEvent::DoubleClick { .. }
            ) {
                if let Ok(tx) = tray_tx.lock() {
                    let _ = tx.send(event);
                }
                PostMessageW(ctrl_raw as HWND, WM_APP_TRAY, 0, 0);
            }
        }));
        let (menu_tx, menu_rx) = mpsc::channel();
        let menu_tx = Mutex::new(menu_tx);
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Ok(tx) = menu_tx.lock() {
                let _ = tx.send(event);
            }
            PostMessageW(ctrl_raw as HWND, WM_APP_MENU, 0, 0);
        }));

        let settings =
            Paths::from_env().and_then(|p| p.state.parent().map(|d| d.join("settings.json")));
        let show_used = settings
            .as_deref()
            .and_then(usage::read_json)
            .and_then(|v| v.get("showUsed").and_then(|b| b.as_bool()))
            .unwrap_or(false);
        if startup_enabled() {
            set_startup(true); // keep the path right if the exe was moved
        }

        let details = MenuItem::new("Show details", true, None);
        let used_item = CheckMenuItem::new("Show % used", true, show_used, None);
        let startup_item = CheckMenuItem::new("Start with Windows", true, startup_enabled(), None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        let _ = menu.append_items(&[
            &details,
            &used_item,
            &PredefinedMenuItem::separator(),
            &startup_item,
            &PredefinedMenuItem::separator(),
            &quit,
        ]);
        let size = icon_size();
        let blank = icon::render(
            size,
            [IconRow {
                fill: None,
                mark: None,
                level: Level::None,
            }; 2],
            light_taskbar(),
            false,
        );
        let tray = TrayIconBuilder::new()
            .with_tooltip("Claude usage: reading…")
            .with_icon(Icon::from_rgba(blank, size, size).expect("icon"))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build();
        let Ok(tray) = tray else {
            return;
        };

        let shared: Arc<Mutex<Option<Result<Reading, String>>>> = Arc::default();
        APP.with(|app| {
            *app.borrow_mut() = Some(App {
                tray: Some(tray),
                details_id: details.id().clone(),
                quit_id: quit.id().clone(),
                used_item,
                startup_item,
                show_used,
                reading: None,
                error: String::new(),
                shared: shared.clone(),
                tray_rx,
                menu_rx,
                settings,
                last_icon: Vec::new(),
                last_tip: String::new(),
            })
        });

        std::thread::spawn(move || worker(shared, ctrl_raw));
        SetTimer(ctrl, TICK_TIMER, 60_000, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Reads the usage every 30 seconds; `usage::read` decides whether to ask Anthropic.
fn worker(shared: Arc<Mutex<Option<Result<Reading, String>>>>, ctrl_raw: isize) {
    let mut live = HttpLive;
    loop {
        let now = chrono::Utc::now().timestamp_millis() as f64;
        let result = match Paths::from_env() {
            Some(paths) => usage::read(&paths, now, &chrono::Local, &mut live, false),
            None => Err("Can't find your user folder (USERPROFILE is not set)".to_string()),
        };
        if let Ok(mut slot) = shared.lock() {
            *slot = Some(result);
        }
        unsafe { PostMessageW(ctrl_raw as HWND, WM_APP_DATA, 0, 0) };
        std::thread::sleep(READ_EVERY);
    }
}

fn now_ms() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

fn time_fmt(hour: u32, minute: u32) -> String {
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        st.wYear = 2000;
        st.wMonth = 1;
        st.wDay = 1;
        st.wHour = hour as u16;
        st.wMinute = minute as u16;
        let mut buf = [0u16; 64];
        let n = GetTimeFormatEx(
            null(),
            TIME_NOSECONDS,
            &st,
            null(),
            buf.as_mut_ptr(),
            buf.len() as i32,
        );
        if n > 1 {
            String::from_utf16_lossy(&buf[..n as usize - 1])
        } else {
            present::time_12h(hour, minute)
        }
    }
}

unsafe extern "system" fn ctrl_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_DATA => {
            with_app(|app| {
                let result = app.shared.lock().ok().and_then(|mut s| s.take());
                match result {
                    Some(Ok(reading)) => {
                        app.reading = Some(reading);
                        app.error.clear();
                    }
                    // On failure keep the last reading: the popup shows its age and the error.
                    Some(Err(error)) => app.error = error,
                    None => {}
                }
                refresh(app);
            });
            0
        }
        WM_APP_TRAY => {
            let mut open = false;
            with_app(|app| {
                while let Ok(event) = app.tray_rx.try_recv() {
                    match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } => toggle_used(app),
                        // A double click is two clicks (which toggle twice) and then this.
                        TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } => open = true,
                        _ => {}
                    }
                }
            });
            if open {
                show_popup();
            }
            0
        }
        WM_APP_MENU => {
            let mut open = false;
            let mut quit = false;
            with_app(|app| {
                while let Ok(event) = app.menu_rx.try_recv() {
                    if event.id == app.details_id {
                        open = true;
                    } else if event.id == *app.used_item.id() {
                        toggle_used(app);
                    } else if event.id == *app.startup_item.id() {
                        set_startup(!startup_enabled());
                        app.startup_item.set_checked(startup_enabled());
                    } else if event.id == app.quit_id {
                        quit = true;
                    }
                }
            });
            if quit {
                close_popup();
                with_app(|app| drop(app.tray.take())); // removes the icon at once
                PostQuitMessage(0);
            } else if open {
                show_popup();
            }
            0
        }
        WM_TIMER | WM_SETTINGCHANGE | WM_DISPLAYCHANGE => {
            if msg == WM_SETTINGCHANGE || msg == WM_DISPLAYCHANGE {
                with_app(|app| app.last_icon.clear());
            }
            with_app(refresh);
            if msg == WM_TIMER {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                f(app);
            }
        }
    });
}

fn toggle_used(app: &mut App) {
    app.show_used = !app.show_used;
    app.used_item.set_checked(app.show_used);
    if let Some(path) = &app.settings {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(
            path,
            serde_json::json!({ "showUsed": app.show_used }).to_string(),
        );
    }
    refresh(app);
}

/// Redraw the tray icon, its tooltip and the popup, if open, from the last reading.
fn refresh(app: &mut App) {
    let ctx = Ctx {
        now: now_ms(),
        tz: &chrono::Local,
        show_used: app.show_used,
        time_fmt: &time_fmt,
    };
    let reading = app.reading.as_ref();
    let row = |w: Option<&usage::Window>| IconRow {
        fill: ctx
            .shown_of(w.map(|w| w as &dyn present::Usage))
            .map(|v| v / 100.0),
        mark: ctx.mark_of(w),
        level: ctx.level_of(w),
    };
    let rows = [
        row(reading.and_then(|r| r.session.as_ref())),
        row(reading.and_then(|r| r.weekly.as_ref())),
    ];
    let size = icon_size();
    let pixels = icon::render(size, rows, light_taskbar(), ctx.is_stale(reading));
    if let Some(tray) = &app.tray {
        if pixels != app.last_icon {
            if let Ok(icon) = Icon::from_rgba(pixels.clone(), size, size) {
                let _ = tray.set_icon(Some(icon));
                app.last_icon = pixels;
            }
        }
        let tip = ctx.tooltip(reading, &app.error);
        if tip != app.last_tip {
            let _ = tray.set_tooltip(Some(&tip));
            app.last_tip = tip;
        }
    }
    POPUP_LINES.with(|l| *l.borrow_mut() = ctx.popup(reading, &app.error));
    let popup = POPUP.get();
    if !popup.is_null() {
        unsafe {
            place_popup(popup);
            InvalidateRect(popup, null(), 1);
        }
    }
}

fn icon_size() -> u32 {
    unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).clamp(16, 64) as u32 }
}

fn reg_dword(key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value: u32 = 0;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut value as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

/// Whether the taskbar is light (Windows 11 light mode); a missing value means dark (the Windows 10 default).
fn light_taskbar() -> bool {
    reg_dword(THEME_KEY, "SystemUsesLightTheme") == Some(1)
}

fn startup_enabled() -> bool {
    let (key, name) = (wide(RUN_KEY), wide(RUN_NAME));
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    status == ERROR_SUCCESS
}

fn set_startup(on: bool) {
    let (key, name) = (wide(RUN_KEY), wide(RUN_NAME));
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let data = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr() as *const c_void,
                (data.len() * 2) as u32,
            );
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

// --- The detail popup ----------------------------------------------------------------------------

fn close_popup() {
    let popup = POPUP.get();
    if !popup.is_null() {
        unsafe { DestroyWindow(popup) };
    }
}

fn show_popup() {
    if !POPUP.get().is_null() {
        close_popup();
        return;
    }
    with_app(refresh); // fresh lines and "now"
    unsafe {
        let mut anchor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut anchor);
        POPUP_ANCHOR.set(anchor);
        let class = wide("ClaudeUsageBarPopup");
        let title = wide("Claude usage");
        let popup = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            anchor.x,
            anchor.y,
            100,
            100,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if popup.is_null() {
            return;
        }
        POPUP.set(popup);
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            popup,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &round as *const _ as *const c_void,
            4,
        );
        place_popup(popup);
        ShowWindow(popup, SW_SHOW);
        SetForegroundWindow(popup);
    }
}

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

/// Size the popup to its lines and put it next to the tray, inside the work area.
unsafe fn place_popup(popup: HWND) {
    let dpi = GetDpiForWindow(popup).max(96);
    let width = scale(340, dpi);
    let hdc = GetDC(popup);
    let height = POPUP_LINES.with(|l| layout(hdc, dpi, &l.borrow(), width, false));
    ReleaseDC(popup, hdc);

    let anchor = POPUP_ANCHOR.get();
    let monitor = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let work = info.rcWork;
    let margin = scale(8, dpi);
    // The taskbar is where the cursor is outside the work area.
    let x = if anchor.x >= work.right {
        work.right - width - margin
    } else if anchor.x < work.left {
        work.left + margin
    } else {
        (anchor.x - width / 2).clamp(
            work.left + margin,
            (work.right - width - margin).max(work.left),
        )
    };
    let y = if anchor.y >= work.bottom {
        work.bottom - height - margin
    } else if anchor.y < work.top {
        work.top + margin
    } else {
        (anchor.y - height - margin).clamp(
            work.top + margin,
            (work.bottom - height - margin).max(work.top),
        )
    };
    SetWindowPos(popup, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
}

struct Fonts {
    normal: HFONT,
    bold: HFONT,
    note: HFONT,
}

impl Fonts {
    unsafe fn new(dpi: u32) -> Fonts {
        let face = wide("Segoe UI");
        let make = |pt: i32, weight: i32, italic: u32| {
            CreateFontW(
                -(pt * dpi as i32 / 72),
                0,
                0,
                0,
                weight,
                italic,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                0,
                face.as_ptr(),
            )
        };
        Fonts {
            normal: make(10, FW_NORMAL as i32, 0),
            bold: make(10, FW_SEMIBOLD as i32, 0),
            note: make(9, FW_NORMAL as i32, 1),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.normal as HGDIOBJ);
            DeleteObject(self.bold as HGDIOBJ);
            DeleteObject(self.note as HGDIOBJ);
        }
    }
}

fn level_colour(level: Level, ordinary: u32) -> u32 {
    match level {
        Level::None => NO_DATA,
        Level::Fine => ordinary,
        Level::Warn => ORANGE,
        Level::Danger => RED,
    }
}

/// Halfway to white, for numbers more than 15 minutes old.
fn faded(c: u32) -> u32 {
    let mix = |shift: u32| ((((c >> shift) & 0xFF) + 0xFF) / 2) << shift;
    mix(0) | mix(8) | mix(16)
}

unsafe fn fill(hdc: HDC, rect: RECT, colour: u32) {
    let brush = CreateSolidBrush(colour);
    FillRect(hdc, &rect, brush);
    DeleteObject(brush as HGDIOBJ);
}

/// Draw `text` wrapped in [left, right) from y; returns its height. Measures only when `paint` is false.
#[allow(clippy::too_many_arguments)]
unsafe fn text(
    hdc: HDC,
    font: HFONT,
    colour: u32,
    s: &str,
    left: i32,
    right: i32,
    y: i32,
    flags: u32,
    paint: bool,
) -> i32 {
    SelectObject(hdc, font as HGDIOBJ);
    let w: Vec<u16> = s.encode_utf16().collect();
    let mut rect = RECT {
        left,
        top: y,
        right,
        bottom: y + 10_000,
    };
    DrawTextW(
        hdc,
        w.as_ptr(),
        w.len() as i32,
        &mut rect,
        flags | DT_CALCRECT | DT_NOPREFIX,
    );
    let height = rect.bottom - rect.top;
    if paint {
        SetTextColor(hdc, colour);
        let mut rect = RECT {
            left,
            top: y,
            right,
            bottom: y + height,
        };
        DrawTextW(
            hdc,
            w.as_ptr(),
            w.len() as i32,
            &mut rect,
            flags | DT_NOPREFIX,
        );
    }
    height
}

/// Lay out (and, when `paint`, draw) the popup lines; returns the total height.
unsafe fn layout(hdc: HDC, dpi: u32, lines: &[Line], width: i32, paint: bool) -> i32 {
    let fonts = Fonts::new(dpi);
    let pad = scale(14, dpi);
    let (left, right) = (pad, width - pad);
    let mut y = pad;
    let old_font = SelectObject(hdc, fonts.normal as HGDIOBJ);
    SetBkMode(hdc, TRANSPARENT as i32);
    for line in lines {
        match line {
            Line::Heading {
                label,
                value,
                level,
            } => {
                let h = text(
                    hdc,
                    fonts.bold,
                    TEXT,
                    label,
                    left,
                    right,
                    y,
                    DT_LEFT | DT_SINGLELINE,
                    paint,
                );
                text(
                    hdc,
                    fonts.normal,
                    level_colour(*level, TEXT),
                    value,
                    left,
                    right,
                    y,
                    DT_RIGHT | DT_SINGLELINE,
                    paint,
                );
                y += h + scale(4, dpi);
            }
            Line::Bar {
                fill: amount,
                mark,
                level,
                dim,
            } => {
                let h = scale(6, dpi);
                let ext = scale(3, dpi);
                y += ext;
                if paint {
                    let colour = |c: u32| if *dim { faded(c) } else { c };
                    fill(
                        hdc,
                        RECT {
                            left,
                            top: y,
                            right,
                            bottom: y + h,
                        },
                        TRACK,
                    );
                    let end =
                        left + ((right - left) as f64 * amount.clamp(0.0, 1.0)).round() as i32;
                    if end > left {
                        fill(
                            hdc,
                            RECT {
                                left,
                                top: y,
                                right: end,
                                bottom: y + h,
                            },
                            colour(level_colour(*level, ACCENT)),
                        );
                    }
                    if let Some(m) = mark {
                        let mw = scale(2, dpi).max(2);
                        let mx = (left
                            + ((right - left) as f64 * m.clamp(0.0, 1.0)).round() as i32
                            - mw / 2)
                            .clamp(left, right - mw);
                        fill(
                            hdc,
                            RECT {
                                left: mx,
                                top: y - ext,
                                right: mx + mw,
                                bottom: y + h + ext,
                            },
                            colour(TEXT),
                        );
                    }
                }
                y += h + ext + scale(6, dpi);
            }
            Line::Text(s) => {
                y += text(
                    hdc,
                    fonts.normal,
                    SECONDARY,
                    s,
                    left,
                    right,
                    y,
                    DT_LEFT | DT_WORDBREAK,
                    paint,
                ) + scale(2, dpi);
            }
            Line::Pace { text: s, level } => {
                y += text(
                    hdc,
                    fonts.normal,
                    level_colour(*level, SECONDARY),
                    s,
                    left,
                    right,
                    y,
                    DT_LEFT | DT_WORDBREAK,
                    paint,
                ) + scale(2, dpi);
            }
            Line::Note(s) => {
                y += text(
                    hdc,
                    fonts.note,
                    NOTE,
                    s,
                    left,
                    right,
                    y,
                    DT_LEFT | DT_WORDBREAK,
                    paint,
                ) + scale(1, dpi);
            }
            Line::Gap => y += scale(10, dpi),
        }
    }
    SelectObject(hdc, old_font);
    y + pad
}

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rect: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rect);
            fill(hdc, rect, BG);
            // A thin light-grey border.
            let pen = CreatePen(PS_SOLID, 1, BORDER);
            let old_pen = SelectObject(hdc, pen as HGDIOBJ);
            let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            Rectangle(hdc, rect.left, rect.top, rect.right, rect.bottom);
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            DeleteObject(pen as HGDIOBJ);
            let dpi = GetDpiForWindow(hwnd).max(96);
            POPUP_LINES.with(|l| layout(hdc, dpi, &l.borrow(), rect.right - rect.left, true));
            EndPaint(hwnd, &ps);
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE as usize => {
            DestroyWindow(hwnd);
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            DestroyWindow(hwnd);
            0
        }
        WM_DPICHANGED => {
            place_popup(hwnd);
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_DESTROY => {
            if POPUP.get() == hwnd {
                POPUP.set(null_mut());
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
