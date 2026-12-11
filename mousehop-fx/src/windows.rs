//! Topmost layered click-through HWND teleport overlay.

use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, HWND_TOPMOST, KillTimer, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WM_DESTROY, WM_TIMER, WM_USER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::TeleportFx;
use crate::geometry::{EdgeSegment, Phase, PortalPoint};
use crate::noop::NoopFx;
use crate::render::{
    OverlayBounds, frame_interval_ms, overlay_bounds, render_frame, total_duration_ms,
};

const WM_TELEPORT_PLAY: u32 = WM_USER + 42;
const TIMER_ID: usize = 1;
const CLASS_NAME: windows::core::PCWSTR = w!("mousehop-teleport-fx");

#[derive(Clone, Copy)]
struct PlayMsg {
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
}

struct WindowsFx {
    thread_id: u32,
}

impl TeleportFx for WindowsFx {
    fn play(&self, phase: Phase, segment: EdgeSegment, portal: PortalPoint) {
        if segment.is_empty() {
            return;
        }
        let boxed = Box::new(PlayMsg {
            phase,
            segment,
            portal,
        });
        let ptr = Box::into_raw(boxed) as usize;
        unsafe {
            if let Err(e) =
                PostThreadMessageW(self.thread_id, WM_TELEPORT_PLAY, WPARAM(ptr), LPARAM(0))
            {
                // Reclaim the box so a failed post does not leak.
                drop(Box::from_raw(ptr as *mut PlayMsg));
                static WARNED: AtomicBool = AtomicBool::new(false);
                if !WARNED.swap(true, Ordering::SeqCst) {
                    log::warn!("teleport FX: PostThreadMessageW failed: {e}");
                }
            }
        }
    }
}

struct Anim {
    hwnd: HWND,
    hdc_mem: HDC,
    hbitmap: HBITMAP,
    old_obj: *mut core::ffi::c_void,
    bits: *mut u8,
    bounds: OverlayBounds,
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
    started: Instant,
    pixels: Vec<u8>,
}

pub(crate) fn create() -> Arc<dyn TeleportFx> {
    static WARNED: AtomicBool = AtomicBool::new(false);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<u32>>(1);

    let spawn = thread::Builder::new()
        .name("mousehop-teleport-fx".into())
        .spawn(move || ui_thread_main(ready_tx));

    if spawn.is_err() {
        if !WARNED.swap(true, Ordering::SeqCst) {
            log::warn!("teleport FX: failed to spawn Windows overlay thread");
        }
        return Arc::new(NoopFx);
    }

    match ready_rx.recv() {
        Ok(Some(thread_id)) => Arc::new(WindowsFx { thread_id }),
        _ => {
            if !WARNED.swap(true, Ordering::SeqCst) {
                log::warn!("teleport FX: Windows overlay thread failed to initialize");
            }
            Arc::new(NoopFx)
        }
    }
}

fn ui_thread_main(ready_tx: SyncSender<Option<u32>>) {
    unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(h) => h.into(),
            Err(e) => {
                log::warn!("teleport FX: GetModuleHandleW failed: {e}");
                let _ = ready_tx.send(None);
                return;
            }
        };

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        // Force a message queue for this thread.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);

        let thread_id = windows::Win32::System::Threading::GetCurrentThreadId();
        if ready_tx.send(Some(thread_id)).is_err() {
            return;
        }

        let mut anim: Option<Anim> = None;

        loop {
            let ok = GetMessageW(&mut msg, None, 0, 0);
            if !ok.as_bool() {
                // 0 == WM_QUIT, -1 == error
                break;
            }

            if msg.message == WM_TELEPORT_PLAY {
                let play = Box::from_raw(msg.wParam.0 as *mut PlayMsg);
                stop_anim(&mut anim);
                match start_anim(*play) {
                    Ok(a) => {
                        anim = Some(a);
                        let _ = SetTimer(None, TIMER_ID, frame_interval_ms() as u32, None);
                    }
                    Err(e) => log::warn!("teleport FX: start_anim failed: {e}"),
                }
                continue;
            }

            if msg.message == WM_TIMER && msg.wParam.0 == TIMER_ID {
                if let Some(a) = anim.as_mut() {
                    let elapsed = a.started.elapsed().as_millis() as u64;
                    if elapsed >= total_duration_ms() {
                        stop_anim(&mut anim);
                        let _ = KillTimer(None, TIMER_ID);
                    } else {
                        paint_frame(a, elapsed);
                    }
                }
                continue;
            }

            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        stop_anim(&mut anim);
        let _ = KillTimer(None, TIMER_ID);
    }
}

unsafe fn start_anim(play: PlayMsg) -> Result<Anim, String> {
    let bounds = overlay_bounds(play.segment, play.portal);
    let width = bounds.width.max(1);
    let height = bounds.height.max(1);
    let pixel_count = (width * height * 4) as usize;

    let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        CLASS_NAME,
        w!("mousehop-teleport-fx"),
        WS_POPUP,
        bounds.x,
        bounds.y,
        width,
        height,
        None,
        None,
        Some(instance),
        None,
    )
    .map_err(|e| e.to_string())?;

    let hdc_screen = GetDC(None);
    if hdc_screen.is_invalid() {
        let _ = DestroyWindow(hwnd);
        return Err("GetDC failed".into());
    }
    let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
    if hdc_mem.is_invalid() {
        ReleaseDC(None, hdc_screen);
        let _ = DestroyWindow(hwnd);
        return Err("CreateCompatibleDC failed".into());
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let hbitmap = CreateDIBSection(Some(hdc_mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        .map_err(|e| {
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(None, hdc_screen);
            let _ = DestroyWindow(hwnd);
            e.to_string()
        })?;

    let old_obj = SelectObject(hdc_mem, hbitmap.into());
    ReleaseDC(None, hdc_screen);

    let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        bounds.x,
        bounds.y,
        width,
        height,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );

    let mut anim = Anim {
        hwnd,
        hdc_mem,
        hbitmap,
        old_obj: old_obj.0,
        bits: bits.cast(),
        bounds,
        phase: play.phase,
        segment: play.segment,
        portal: play.portal,
        started: Instant::now(),
        pixels: vec![0u8; pixel_count],
    };
    paint_frame(&mut anim, 0);
    Ok(anim)
}

unsafe fn paint_frame(anim: &mut Anim, elapsed_ms: u64) {
    render_frame(
        &mut anim.pixels,
        anim.bounds,
        anim.segment,
        anim.portal,
        anim.phase,
        elapsed_ms,
    );
    if !anim.bits.is_null() {
        std::ptr::copy_nonoverlapping(anim.pixels.as_ptr(), anim.bits, anim.pixels.len());
    }

    let hdc_screen = GetDC(None);
    if hdc_screen.is_invalid() {
        return;
    }

    let src_pos = POINT { x: 0, y: 0 };
    let dst_pos = POINT {
        x: anim.bounds.x,
        y: anim.bounds.y,
    };
    let size = SIZE {
        cx: anim.bounds.width,
        cy: anim.bounds.height,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let _ = UpdateLayeredWindow(
        anim.hwnd,
        Some(hdc_screen),
        Some(&dst_pos),
        Some(&size),
        Some(anim.hdc_mem),
        Some(&src_pos),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    ReleaseDC(None, hdc_screen);
}

unsafe fn stop_anim(anim: &mut Option<Anim>) {
    if let Some(a) = anim.take() {
        let _ = SelectObject(a.hdc_mem, windows::Win32::Graphics::Gdi::HGDIOBJ(a.old_obj));
        let _ = DeleteObject(a.hbitmap.into());
        let _ = DeleteDC(a.hdc_mem);
        let _ = DestroyWindow(a.hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
