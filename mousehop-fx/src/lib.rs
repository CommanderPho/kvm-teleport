//! Soft edge-segment pulse + portal flash for cursor teleports.
//!
//! Daemon-owned overlays: never block capture/emulation. Platform backends
//! that cannot create overlays fall back to a logged no-op.

mod geometry;
mod noop;
mod render;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::sync::Arc;

pub use geometry::{
    ENTER_PORTAL_WINDOW_PX, EdgeSegment, Phase, PortalPoint, enter_segment_around_portal,
    enter_segment_from_layout, exit_segment_from_armed, exit_segment_from_position,
};
pub use render::{PULSE_MS, PORTAL_MS, STRIP_THICKNESS_PX};

/// Fire-and-forget teleport overlay.
pub trait TeleportFx: Send + Sync {
    fn play(&self, phase: Phase, segment: EdgeSegment, portal: PortalPoint);
}

/// Construct the best available overlay backend for this platform.
pub fn create() -> Arc<dyn TeleportFx> {
    if std::env::var_os("MOUSEHOP_NO_TELEPORT_FX").is_some() {
        log::info!("teleport FX disabled via MOUSEHOP_NO_TELEPORT_FX");
        return Arc::new(noop::NoopFx);
    }

    #[cfg(windows)]
    {
        return windows::create();
    }
    #[cfg(target_os = "macos")]
    {
        return macos::create();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return linux::create();
    }
    #[cfg(not(any(
        windows,
        target_os = "macos",
        all(unix, not(target_os = "macos"))
    )))]
    {
        Arc::new(noop::NoopFx)
    }
}
