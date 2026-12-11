use async_trait::async_trait;
use core::task::{Context, Poll};
use event_thread::EventThread;
use futures::Stream;
use std::pin::Pin;

use std::task::ready;
use tokio::sync::mpsc::{Receiver, channel};

use input_event::CrossingModifier;
use input_event::display::DisplayLayout;

use super::{Capture, CaptureError, CaptureEvent, Position};

mod display_util;
mod event_thread;

pub struct WindowsInputCapture {
    event_rx: Receiver<(Position, CaptureEvent)>,
    event_thread: EventThread,
}

#[async_trait]
impl Capture for WindowsInputCapture {
    async fn create(&mut self, pos: Position) -> Result<(), CaptureError> {
        self.event_thread.create(pos);
        Ok(())
    }

    async fn destroy(&mut self, pos: Position) -> Result<(), CaptureError> {
        self.event_thread.destroy(pos);
        Ok(())
    }

    async fn release(&mut self, _warp_target: Option<(i32, i32)>) -> Result<(), CaptureError> {
        self.event_thread.release_capture();
        Ok(())
    }

    async fn set_crossing_modifier(
        &mut self,
        pos: Position,
        modifier: Option<CrossingModifier>,
    ) -> Result<(), CaptureError> {
        self.event_thread.set_crossing_modifier(pos, modifier);
        Ok(())
    }

    async fn terminate(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }

    fn display_bounds(&self) -> Option<(u32, u32)> {
        let layout = self.display_layout()?;
        layout.size()
    }

    fn display_origin(&self) -> (i32, i32) {
        self.display_layout()
            .and_then(|layout| layout.origin())
            .unwrap_or((0, 0))
    }

    fn display_layout(&self) -> Option<DisplayLayout> {
        let rects = self.event_thread.display_snapshot().lock().ok()?.clone();
        if rects.is_empty() {
            return None;
        }
        let layout = DisplayLayout::new(rects);
        (!layout.is_empty()).then_some(layout)
    }
}

impl WindowsInputCapture {
    pub(crate) fn new() -> Self {
        // Deep buffer: the low-level hook procs feed this and must
        // never block (a blocked WH_MOUSE_LL/WH_KEYBOARD_LL proc
        // freezes input system-wide and the OS then removes the
        // hook). A capacity of 10 filled almost immediately under
        // any consumer stall; 1024 rides out brief stalls so the
        // hooks' try_send path rarely has to drop an event.
        let (event_tx, event_rx) = channel(1024);
        let event_thread = EventThread::new(event_tx);
        Self {
            event_thread,
            event_rx,
        }
    }
}

impl Stream for WindowsInputCapture {
    type Item = Result<(Position, CaptureEvent), CaptureError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match ready!(self.event_rx.poll_recv(cx)) {
            None => Poll::Ready(None),
            Some(e) => Poll::Ready(Some(Ok(e))),
        }
    }
}
