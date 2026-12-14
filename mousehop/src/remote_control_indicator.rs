//! Host-side “currently controlling remote X” indicator.
//!
//! Windows shows a centered click-through overlay from the daemon.
//! Other platforms use a no-op stub so capture call sites stay
//! unconditional.

#[cfg(windows)]
mod windows_impl {
    pub(crate) use crate::windows_remote_indicator::RemoteControlIndicator;
}

#[cfg(not(windows))]
mod stub {
    /// No-op on non-Windows hosts (follow-up platforms later).
    pub(crate) struct RemoteControlIndicator;

    impl RemoteControlIndicator {
        pub(crate) fn new() -> Self {
            Self
        }

        pub(crate) fn show(&self, _label: &str) {}

        pub(crate) fn hide(&self) {}
    }
}

#[cfg(windows)]
pub(crate) use windows_impl::RemoteControlIndicator;

#[cfg(not(windows))]
pub(crate) use stub::RemoteControlIndicator;
