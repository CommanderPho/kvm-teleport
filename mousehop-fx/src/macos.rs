//! Borderless non-activating NSWindow teleport overlay.
//!
//! All AppKit work runs on the process main thread. The daemon parks main on
//! [`run_main`] (NSApplication + CFRunLoop) while Tokio runs off-main; [`play`]
//! hops to the main dispatch queue so overlays actually appear.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use dispatch::Queue;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSScreen, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::TeleportFx;
use crate::geometry::{EdgeSegment, Phase, PortalPoint};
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
        if !APPKIT_RUNNING.load(Ordering::Acquire) {
            static WARNED: AtomicBool = AtomicBool::new(false);
            if !WARNED.swap(true, Ordering::SeqCst) {
                log::warn!(
                    "teleport FX: AppKit main loop not running yet; overlay will be dropped until it is"
                );
            }
        }
        if self
            .tx
            .send(PlayMsg {
                phase,
                segment,
                portal,
            })
            .is_err()
        {
            static WARNED: AtomicBool = AtomicBool::new(false);
            if !WARNED.swap(true, Ordering::SeqCst) {
                log::warn!("teleport FX: macOS play channel closed");
            }
            return;
        }
        // Drain plays on the real main thread (AppKit requirement).
        Queue::main().exec_async(|| {
            MAIN.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.drain_plays();
                }
            });
        });
    }
}

static APPKIT_RUNNING: AtomicBool = AtomicBool::new(false);

thread_local! {
    static MAIN: RefCell<Option<MainState>> = const { RefCell::new(None) };
}

struct Active {
    phase: Phase,
    started: Instant,
    strip: Retained<NSWindow>,
    portal_win: Retained<NSWindow>,
}

struct MainState {
    mtm: MainThreadMarker,
    rx: mpsc::Receiver<PlayMsg>,
    active: Option<Active>,
    tick_scheduled: bool,
}

impl MainState {
    fn drain_plays(&mut self) {
        while let Ok(play) = self.rx.try_recv() {
            if let Some(prev) = self.active.take() {
                prev.strip.close();
                prev.portal_win.close();
            }
            match start(self.mtm, play) {
                Ok(a) => {
                    self.active = Some(a);
                    self.ensure_tick();
                }
                Err(e) => log::warn!("teleport FX: macOS start failed: {e}"),
            }
        }
    }

    fn ensure_tick(&mut self) {
        if self.tick_scheduled || self.active.is_none() {
            return;
        }
        self.tick_scheduled = true;
        let delay = Duration::from_millis(frame_interval_ms());
        Queue::main().exec_after(delay, || {
            MAIN.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.tick_scheduled = false;
                    state.on_tick();
                }
            });
        });
    }

    fn on_tick(&mut self) {
        self.drain_plays();
        let done = if let Some(a) = self.active.as_ref() {
            let elapsed = a.started.elapsed().as_millis() as u64;
            if elapsed >= total_duration_ms() {
                true
            } else {
                apply_alphas(a, elapsed);
                false
            }
        } else {
            false
        };
        if done {
            if let Some(prev) = self.active.take() {
                prev.strip.close();
                prev.portal_win.close();
            }
        }
        if self.active.is_some() {
            self.ensure_tick();
        }
    }
}

pub(crate) fn create() -> Arc<dyn TeleportFx> {
    static WARNED: AtomicBool = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel::<PlayMsg>();

    // Install main-thread state as soon as AppKit main is available. If the
    // daemon has not parked main yet, queue the install on the main queue.
    Queue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if !WARNED.swap(true, Ordering::SeqCst) {
                log::warn!(
                    "teleport FX: MainThreadMarker unavailable on main queue — overlays disabled"
                );
            }
            return;
        };
        MAIN.with(|slot| {
            let mut state = MainState {
                mtm,
                rx,
                active: None,
                tick_scheduled: false,
            };
            // Drain any plays that arrived before AppKit was ready.
            state.drain_plays();
            *slot.borrow_mut() = Some(state);
        });
        log::info!("teleport FX: macOS AppKit overlay ready on main thread");
    });

    Arc::new(MacosFx { tx })
}

/// Park the process main thread on AppKit + CFRunLoop. Call from the daemon
/// main thread after spawning Tokio off-main. Returns when [`stop_main`] runs.
pub fn run_main() {
    let Some(mtm) = MainThreadMarker::new() else {
        log::error!("teleport FX: macos_run_main must be called on the process main thread");
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    APPKIT_RUNNING.store(true, Ordering::Release);
    log::info!("teleport FX: AppKit main loop starting");
    unsafe {
        CFRunLoopRun();
    }
    APPKIT_RUNNING.store(false, Ordering::Release);
    log::info!("teleport FX: AppKit main loop stopped");
}

/// Stop the AppKit CFRunLoop started by [`run_main`].
pub fn stop_main() {
    unsafe {
        let rl = CFRunLoopGetMain();
        if !rl.is_null() {
            CFRunLoopStop(rl);
        }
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

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopRun();
    fn CFRunLoopGetMain() -> *mut std::ffi::c_void;
    fn CFRunLoopStop(rl: *mut std::ffi::c_void);
}
