//! Windows host overlay: a centered, click-through panel naming the
//! peer that currently has outbound mouse/keyboard focus.
//!
//! Lives in the daemon (not GTK) so it still appears when the prefs
//! window is tray-hidden. Failures to create the HWND are logged once
//! and become a silent no-op — capture must never block on visuals.
//!
//! The UI thread starts lazily on the first [`RemoteControlIndicator::show`]
//! so unit tests that never enter a remote pay nothing.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
    DEFAULT_CHARSET, DEFAULT_PITCH, DeleteObject, DrawTextW, EndPaint, FillRect, GetStockObject,
    InvalidateRect, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, DT_CENTER,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, HBRUSH, HFONT,
    NULL_BRUSH, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    LoadCursorW, PostThreadMessageW, RegisterClassW, SetLayeredWindowAttributes, SetWindowPos,
    ShowWindow, SystemParametersInfoW, TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    HCURSOR, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, MSG, SPI_GETWORKAREA, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_DESTROY, WM_PAINT, WM_QUIT, WM_USER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

const WM_INDICATOR_CMD: u32 = WM_USER + 40;

/// Logical panel size (device pixels at 100% DPI; Windows scales with the
/// process DPI awareness already in effect).
const PANEL_W: i32 = 480;
const PANEL_H: i32 = 160;

const TITLE: &str = "Controlling remote";

/// ERROR_CLASS_ALREADY_EXISTS — RegisterClassW after a prior successful
/// registration in this process.
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;

enum Cmd {
    Show(String),
    Hide,
    Quit,
}

struct Worker {
    tx: Sender<Cmd>,
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

/// Handle used by [`crate::capture::CaptureTask`] to drive the overlay.
pub(crate) struct RemoteControlIndicator {
    worker: Mutex<Option<Worker>>,
}

impl RemoteControlIndicator {
    pub(crate) fn new() -> Self {
        Self {
            worker: Mutex::new(None),
        }
    }

    pub(crate) fn show(&self, label: &str) {
        let mut guard = match self.worker.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if guard.is_none() {
            *guard = start_worker();
        }
        let Some(worker) = guard.as_ref() else {
            return;
        };
        if worker.thread_id == 0 {
            return;
        }
        let _ = worker.tx.send(Cmd::Show(label.to_owned()));
        wake(worker.thread_id);
    }

    pub(crate) fn hide(&self) {
        let guard = match self.worker.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(worker) = guard.as_ref() else {
            return;
        };
        if worker.thread_id == 0 {
            return;
        }
        let _ = worker.tx.send(Cmd::Hide);
        wake(worker.thread_id);
    }
}

impl Drop for RemoteControlIndicator {
    fn drop(&mut self) {
        let Some(mut worker) = self.worker.get_mut().ok().and_then(|w| w.take()) else {
            return;
        };
        if worker.thread_id != 0 {
            let _ = worker.tx.send(Cmd::Quit);
            wake(worker.thread_id);
        }
        if let Some(join) = worker.join.take() {
            let _ = join.join();
        }
    }
}

fn start_worker() -> Option<Worker> {
    let (tx, rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    let join = thread::Builder::new()
        .name("mousehop-remote-indicator".into())
        .spawn(move || ui_thread(rx, ready_tx))
        .ok()?;

    let thread_id = match ready_rx.recv() {
        Ok(id) => id,
        Err(_) => {
            log::warn!(
                "windows_remote_indicator: UI thread failed to start — \
                 remote-control panel disabled"
            );
            let _ = join.join();
            return None;
        }
    };

    Some(Worker {
        tx,
        thread_id,
        join: Some(join),
    })
}

fn wake(thread_id: u32) {
    unsafe {
        let _ = PostThreadMessageW(thread_id, WM_INDICATOR_CMD, WPARAM(0), LPARAM(0));
    }
}

struct UiState {
    hwnd: HWND,
    label: String,
    title_font: HFONT,
    label_font: HFONT,
    bg_brush: HBRUSH,
    alive: bool,
}

thread_local! {
    static CURRENT_LABEL: RefCell<String> = const { RefCell::new(String::new()) };
    static PAINT_RESOURCES: RefCell<Option<(HBRUSH, HFONT, HFONT)>> =
        const { RefCell::new(None) };
}

fn ui_thread(rx: Receiver<Cmd>, ready: Sender<u32>) {
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = ready.send(thread_id);

    let mut state = match create_ui() {
        Ok(state) => {
            publish_paint_resources(&state);
            state
        }
        Err(e) => {
            log::warn!(
                "windows_remote_indicator: could not create overlay ({e}) — \
                 remote-control panel disabled"
            );
            while let Ok(cmd) = rx.recv() {
                if matches!(cmd, Cmd::Quit) {
                    break;
                }
            }
            return;
        }
    };

    loop {
        drain_cmds(&rx, &mut state);

        let mut msg = MSG::default();
        let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        match ret.0 {
            0 => break,
            x if x > 0 => {
                if msg.message == WM_INDICATOR_CMD {
                    drain_cmds(&rx, &mut state);
                    continue;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !state.alive {
                    break;
                }
            }
            _ => {
                log::warn!("windows_remote_indicator: GetMessageW failed");
                break;
            }
        }
    }

    destroy_ui(&mut state);
}

fn drain_cmds(rx: &Receiver<Cmd>, state: &mut UiState) {
    loop {
        match rx.try_recv() {
            Ok(Cmd::Show(label)) => apply_show(state, label),
            Ok(Cmd::Hide) => apply_hide(state),
            Ok(Cmd::Quit) => {
                apply_hide(state);
                post_quit();
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                apply_hide(state);
                post_quit();
                break;
            }
        }
    }
}

fn post_quit() {
    unsafe {
        let _ = PostThreadMessageW(GetCurrentThreadId(), WM_QUIT, WPARAM(0), LPARAM(0));
    }
}

fn apply_show(state: &mut UiState, label: String) {
    state.label = label;
    publish_paint_resources(state);
    position_centered(state.hwnd);
    unsafe {
        let _ = InvalidateRect(Some(state.hwnd), None, true);
        let _ = ShowWindow(state.hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            state.hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn apply_hide(state: &mut UiState) {
    unsafe {
        let _ = ShowWindow(state.hwnd, SW_HIDE);
    }
}

fn publish_paint_resources(state: &UiState) {
    CURRENT_LABEL.with(|cell| {
        *cell.borrow_mut() = state.label.clone();
    });
    PAINT_RESOURCES.with(|cell| {
        *cell.borrow_mut() = Some((state.bg_brush, state.title_font, state.label_font));
    });
}

fn position_centered(hwnd: HWND) {
    let mut work = RECT::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(std::ptr::addr_of_mut!(work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let (x, y) = if ok.is_ok() {
        let width = work.right - work.left;
        let height = work.bottom - work.top;
        (
            work.left + (width - PANEL_W).max(0) / 2,
            work.top + (height - PANEL_H).max(0) / 2,
        )
    } else {
        (100, 100)
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            PANEL_W,
            PANEL_H,
            SWP_NOACTIVATE,
        );
    }
}

fn create_ui() -> windows::core::Result<UiState> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        register_class(instance)?;

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            window_class_name(),
            w!("mousehop-remote-indicator"),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            PANEL_W,
            PANEL_H,
            None,
            None,
            Some(instance),
            None,
        )?;

        SetLayeredWindowAttributes(hwnd, COLORREF(0), 230, LWA_ALPHA)?;

        let title_font = CreateFontW(
            28,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            u32::from(DEFAULT_PITCH.0),
            w!("Segoe UI"),
        );
        let label_font = CreateFontW(
            40,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            u32::from(DEFAULT_PITCH.0),
            w!("Segoe UI"),
        );
        let bg_brush = CreateSolidBrush(COLORREF(0x00201A14));

        Ok(UiState {
            hwnd,
            label: String::new(),
            title_font,
            label_font,
            bg_brush,
            alive: true,
        })
    }
}

fn destroy_ui(state: &mut UiState) {
    unsafe {
        if !state.hwnd.is_invalid() {
            let _ = DestroyWindow(state.hwnd);
            state.hwnd = HWND::default();
        }
        if !state.title_font.is_invalid() {
            let _ = DeleteObject(state.title_font.into());
            state.title_font = HFONT::default();
        }
        if !state.label_font.is_invalid() {
            let _ = DeleteObject(state.label_font.into());
            state.label_font = HFONT::default();
        }
        if !state.bg_brush.is_invalid() {
            let _ = DeleteObject(state.bg_brush.into());
            state.bg_brush = HBRUSH::default();
        }
        state.alive = false;
    }
    PAINT_RESOURCES.with(|cell| {
        *cell.borrow_mut() = None;
    });
    CURRENT_LABEL.with(|cell| {
        cell.borrow_mut().clear();
    });
}

fn register_class(
    instance: windows::Win32::Foundation::HINSTANCE,
) -> windows::core::Result<()> {
    unsafe {
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR::default()),
            hbrBackground: HBRUSH(GetStockObject(NULL_BRUSH).0),
            lpszClassName: window_class_name(),
            ..Default::default()
        };
        let atom = RegisterClassW(&class);
        if atom == 0 {
            let err = windows::core::Error::from_win32();
            if err.code().0 as u32 != ERROR_CLASS_ALREADY_EXISTS {
                return Err(err);
            }
        }
        Ok(())
    }
}

fn window_class_name() -> PCWSTR {
    w!("mousehop-remote-indicator-class")
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn paint(hwnd: HWND) {
    let label = CURRENT_LABEL.with(|cell| cell.borrow().clone());
    let (bg, title_font, label_font) = PAINT_RESOURCES.with(|cell| {
        cell.borrow()
            .map(|(b, t, l)| (b, t, l))
            .unwrap_or_default()
    });

    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_invalid() {
        return;
    }

    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };

    if !bg.is_invalid() {
        let _ = unsafe { FillRect(hdc, &client, bg) };
    }

    unsafe {
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00E8E0D8));
    }

    let mut title_rect = RECT {
        left: client.left + 24,
        top: client.top + 24,
        right: client.right - 24,
        bottom: client.top + 60,
    };
    let mut label_rect = RECT {
        left: client.left + 24,
        top: client.top + 68,
        right: client.right - 24,
        bottom: client.bottom - 24,
    };

    if !title_font.is_invalid() {
        unsafe {
            let _ = SelectObject(hdc, title_font.into());
        }
    }
    let mut title: Vec<u16> = TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        DrawTextW(
            hdc,
            &mut title,
            &mut title_rect,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    if !label_font.is_invalid() {
        unsafe {
            let _ = SelectObject(hdc, label_font.into());
        }
    }
    unsafe {
        let _ = SetTextColor(hdc, COLORREF(0x00FFFFFF));
    }
    let mut label_wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        DrawTextW(
            hdc,
            &mut label_wide,
            &mut label_rect,
            DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }

    let _ = unsafe { EndPaint(hwnd, &ps) };
}
