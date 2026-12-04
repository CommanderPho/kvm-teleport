//! Visual-only layer-shell Overlay teleport flash (independent of capture).

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1},
};

use crate::geometry::{EdgeSegment, Phase, PortalPoint};
use crate::noop::NoopFx;
use crate::render::{
    frame_interval_ms, overlay_bounds, render_frame, total_duration_ms, OverlayBounds,
};
use crate::TeleportFx;
use input_event::display::DisplayEdge;

struct PlayMsg {
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
}

struct LinuxFx {
    tx: Sender<PlayMsg>,
}

impl TeleportFx for LinuxFx {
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
        .spawn(move || match run(rx, &ready_tx) {
            Ok(()) => {}
            Err(e) => {
                let _ = ready_tx.send(false);
                if !WARNED.swap(true, Ordering::SeqCst) {
                    log::warn!("teleport FX: layer-shell unavailable ({e}); using no-op");
                }
            }
        });

    if spawn.is_err() {
        if !WARNED.swap(true, Ordering::SeqCst) {
            log::warn!("teleport FX: failed to spawn Linux overlay thread");
        }
        return Arc::new(NoopFx);
    }

    match ready_rx.recv_timeout(Duration::from_secs(2)) {
        Ok(true) => Arc::new(LinuxFx { tx }),
        _ => Arc::new(NoopFx),
    }
}

struct Globals {
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layer_shell: ZwlrLayerShellV1,
}

struct State {
    globals: Option<Globals>,
    configured: bool,
}

fn run(rx: mpsc::Receiver<PlayMsg>, ready_tx: &mpsc::SyncSender<bool>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut event_queue) =
        registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = event_queue.handle();

    let mut state = State {
        globals: None,
        configured: false,
    };

    let compositor: wl_compositor::WlCompositor = globals
        .bind(&qh, 1..=6, ())
        .map_err(|e| format!("wl_compositor: {e}"))?;
    let shm: wl_shm::WlShm = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| format!("wl_shm: {e}"))?;
    let layer_shell: ZwlrLayerShellV1 = globals
        .bind(&qh, 1..=4, ())
        .map_err(|e| format!("zwlr_layer_shell_v1: {e}"))?;

    state.globals = Some(Globals {
        compositor,
        shm,
        layer_shell,
    });

    event_queue
        .roundtrip(&mut state)
        .map_err(|e| e.to_string())?;

    let _ = ready_tx.send(true);

    let mut active: Option<ActiveSurface> = None;

    loop {
        while let Ok(play) = rx.try_recv() {
            if let Some(prev) = active.take() {
                prev.destroy();
            }
            match start_surface(&mut state, &qh, &mut event_queue, play) {
                Ok(a) => active = Some(a),
                Err(e) => log::debug!("teleport FX: layer surface start failed: {e}"),
            }
        }

        if let Some(a) = active.as_mut() {
            let elapsed = a.started.elapsed().as_millis() as u64;
            if elapsed >= total_duration_ms() {
                if let Some(prev) = active.take() {
                    prev.destroy();
                }
            } else if let Err(e) = a.paint(elapsed) {
                log::debug!("teleport FX: paint failed: {e}");
                if let Some(prev) = active.take() {
                    prev.destroy();
                }
            }
        }

        let _ = event_queue.dispatch_pending(&mut state);
        let _ = conn.flush();
        thread::sleep(Duration::from_millis(frame_interval_ms()));
    }
}

struct ActiveSurface {
    surface: wl_surface::WlSurface,
    layer_surface: ZwlrLayerSurfaceV1,
    file: File,
    buffer: wl_buffer::WlBuffer,
    bounds: OverlayBounds,
    phase: Phase,
    segment: EdgeSegment,
    portal: PortalPoint,
    started: Instant,
    pixels: Vec<u8>,
}

impl ActiveSurface {
    fn paint(&mut self, elapsed_ms: u64) -> Result<(), String> {
        render_frame(
            &mut self.pixels,
            self.bounds,
            self.segment,
            self.portal,
            self.phase,
            elapsed_ms,
        );
        // Wayland ARGB8888 little-endian matches our premultiplied BGRA bytes.
        self.file
            .set_len(0)
            .and_then(|_| self.file.write_all(&self.pixels))
            .map_err(|e| e.to_string())?;
        self.file.flush().map_err(|e| e.to_string())?;
        self.surface.attach(Some(&self.buffer), 0, 0);
        self.surface
            .damage(0, 0, self.bounds.width, self.bounds.height);
        self.surface.commit();
        Ok(())
    }

    fn destroy(self) {
        self.layer_surface.destroy();
        self.surface.destroy();
        self.buffer.destroy();
    }
}

fn start_surface(
    state: &mut State,
    qh: &QueueHandle<State>,
    event_queue: &mut EventQueue<State>,
    play: PlayMsg,
) -> Result<ActiveSurface, String> {
    let g = state.globals.as_ref().ok_or("no globals")?;
    let bounds = overlay_bounds(play.segment, play.portal);
    let width = bounds.width.max(1) as u32;
    let height = bounds.height.max(1) as u32;
    let size = (width * height * 4) as i32;

    let mut file = tempfile::tempfile().map_err(|e| e.to_string())?;
    file.write_all(&vec![0u8; size as usize])
        .map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;

    let pool = g.shm.create_pool(file.as_fd(), size, qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        (width * 4) as i32,
        wl_shm::Format::Argb8888,
        qh,
        (),
    );
    pool.destroy();

    let surface = g.compositor.create_surface(qh, ());
    // `None` output → compositor chooses; margins place us along the edge.
    let layer_surface = g.layer_shell.get_layer_surface(
        &surface,
        None,
        Layer::Overlay,
        "Mousehop Teleport".into(),
        qh,
        (),
    );

    let anchor = match play.segment.edge {
        DisplayEdge::Left => Anchor::Left | Anchor::Top,
        DisplayEdge::Right => Anchor::Right | Anchor::Top,
        DisplayEdge::Top => Anchor::Top | Anchor::Left,
        DisplayEdge::Bottom => Anchor::Bottom | Anchor::Left,
    };
    layer_surface.set_anchor(anchor);
    layer_surface.set_size(width, height);
    layer_surface.set_exclusive_zone(-1);
    apply_margins_for_bounds(&layer_surface, play.segment.edge, bounds);
    surface.set_input_region(None);
    surface.commit();

    state.configured = false;
    for _ in 0..10 {
        event_queue.roundtrip(state).map_err(|e| e.to_string())?;
        if state.configured {
            break;
        }
    }

    let mut active = ActiveSurface {
        surface,
        layer_surface,
        file,
        buffer,
        bounds,
        phase: play.phase,
        segment: play.segment,
        portal: play.portal,
        started: Instant::now(),
        pixels: vec![0u8; (width * height * 4) as usize],
    };
    active.paint(0)?;
    Ok(active)
}

fn apply_margins_for_bounds(
    layer_surface: &ZwlrLayerSurfaceV1,
    edge: DisplayEdge,
    bounds: OverlayBounds,
) {
    match edge {
        DisplayEdge::Left => {
            layer_surface.set_margin(bounds.y, 0, 0, bounds.x.max(0));
        }
        DisplayEdge::Right => {
            layer_surface.set_margin(bounds.y, 0, 0, 0);
        }
        DisplayEdge::Top => {
            layer_surface.set_margin(bounds.y.max(0), 0, 0, bounds.x);
        }
        DisplayEdge::Bottom => {
            layer_surface.set_margin(0, 0, 0, bounds.x);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        surface: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = event {
            surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore ZwlrLayerShellV1);
