//! Borderless non-activating NSWindow teleport overlay.
//!
//! Uses a strip window + a portal window whose background alphas track the
//! shared pulse/portal envelopes (avoids custom NSView draw machinery).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSScreen, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::TeleportFx;
use crate::geometry::{EdgeSegment, Phase, PortalPoint};
use crate::noop::NoopFx;
use crate::render::{
    PORTAL_RADIUS_PX, STRIP_THICKNESS_PX, frame_interval_ms, portal_alpha, pulse_alpha,
    total_duration_ms,
};

struct PlayMsg {
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
}

struct MacosFx {
    tx: Sender<PlayMsg>,
}

impl TeleportFx for MacosFx {
    fn play(&self, phase: Phase, segment: EdgeSegment, portal: PortalPoint) {
        if segment.is_empty() {
            return;
        }
        let _ = self.tx.send(PlayMsg {
            phase,
            segment,
            portal,
        });
    }
}

pub(crate) fn create() -> Arc<dyn TeleportFx> {
    static WARNED: AtomicBool = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel::<PlayMsg>();
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);

    let spawn = thread::Builder::new()
        .name("mousehop-teleport-fx".into())
        .spawn(move || {
            // SAFETY: daemon accessory thread owns only non-activating overlays.
            let mtm = unsafe { MainThreadMarker::new_unchecked() };
            let app = NSApplication::sharedApplication(mtm);
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            let _ = ready_tx.send(true);
            run_loop(mtm, rx);
        });

    if spawn.is_err() {
        if !WARNED.swap(true, Ordering::SeqCst) {
            log::warn!("teleport FX: failed to spawn macOS overlay thread");
        }
        return Arc::new(NoopFx);
    }

    match ready_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(true) => Arc::new(MacosFx { tx }),
        _ => {
            if !WARNED.swap(true, Ordering::SeqCst) {
                log::warn!("teleport FX: macOS overlay thread failed to initialize");
            }
            Arc::new(NoopFx)
        }
    }
}

struct Active {
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
    started: Instant,
    strip: Retained<NSWindow>,
    portal_win: Retained<NSWindow>,
}

fn run_loop(mtm: MainThreadMarker, rx: mpsc::Receiver<PlayMsg>) {
    let mut active: Option<Active> = None;
    loop {
        while let Ok(play) = rx.try_recv() {
            if let Some(prev) = active.take() {
                prev.strip.close();
                prev.portal_win.close();
            }
            match start(mtm, play) {
                Ok(a) => active = Some(a),
                Err(e) => log::debug!("teleport FX: macOS start failed: {e}"),
            }
        }

        if let Some(a) = active.as_ref() {
            let elapsed = a.started.elapsed().as_millis() as u64;
            if elapsed >= total_duration_ms() {
                if let Some(prev) = active.take() {
                    prev.strip.close();
                    prev.portal_win.close();
                }
            } else {
                apply_alphas(a, elapsed);
            }
        }

        thread::sleep(Duration::from_millis(frame_interval_ms()));
    }
}

fn start(mtm: MainThreadMarker, play: PlayMsg) -> Result<Active, String> {
    let screen_h = primary_screen_height(mtm);
    let (sx, sy, sw, sh) = play.segment.strip_rect(STRIP_THICKNESS_PX);
    let strip = make_window(mtm, sx, sy, sw.max(1), sh.max(1), screen_h)?;

    let (px, py) = play.segment.portal_point(play.portal);
    let r = PORTAL_RADIUS_PX;
    let portal_win = make_window(
        mtm,
        px - r,
        py - r,
        (r * 2 + 1).max(1),
        (r * 2 + 1).max(1),
        screen_h,
    )?;

    let active = Active {
        phase: play.phase,
        segment: play.segment,
        portal: play.portal,
        started: Instant::now(),
        strip,
        portal_win,
    };
    apply_alphas(&active, 0);
    Ok(active)
}

fn apply_alphas(active: &Active, elapsed_ms: u64) {
    let pa = pulse_alpha(elapsed_ms, active.phase) as f64;
    let oa = portal_alpha(elapsed_ms, active.phase) as f64;
    let strip_color = NSColor::colorWithCalibratedRed_green_blue_alpha(0.15, 0.45, 0.85, pa * 0.85);
    let portal_color =
        NSColor::colorWithCalibratedRed_green_blue_alpha(0.25, 0.55, 0.95, oa.max(pa * 0.4));
    active.strip.setBackgroundColor(Some(&strip_color));
    active.portal_win.setBackgroundColor(Some(&portal_color));
}

fn make_window(
    mtm: MainThreadMarker,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    screen_h: f64,
) -> Result<Retained<NSWindow>, String> {
    let cocoa_y = screen_h - f64::from(y) - f64::from(h);
    let frame = NSRect::new(
        NSPoint::new(f64::from(x), cocoa_y),
        NSSize::new(f64::from(w), f64::from(h)),
    );
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    win.setOpaque(false);
    win.setBackgroundColor(Some(&NSColor::clearColor()));
    win.setIgnoresMouseEvents(true);
    // Status level sits above normal windows without stealing focus.
    win.setLevel(objc2_app_kit::NSStatusWindowLevel);
    win.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    win.setHasShadow(false);
    win.orderFrontRegardless();
    Ok(win)
}

fn primary_screen_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::mainScreen(mtm)
        .map(|s| s.frame().size.height)
        .unwrap_or(1080.0)
}
