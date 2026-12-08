use crate::{
    capture::{Capture, CaptureType, ICaptureEvent},
    client::ClientManager,
    config::{Config, ConfigClient},
    connect::MousehopConnection,
    crypto,
    discovery::{Discovery, DiscoveryEvent, PrimaryCache},
    dns::{DnsEvent, DnsResolver},
    emulation::{Emulation, EmulationEvent},
    latency::{LatencyProber, ProbeResult},
    listen::{ListenerCreationError, ListenerSession, MousehopListener},
    network::current_network_id,
};
use futures::StreamExt;
use input_capture::clipboard::{ClipboardMonitor, SuppressionList};
use input_capture::frontmost_app;
use input_event::{ClipboardEvent, Event as InputEvent};
use local_channel::mpsc::{Receiver, channel};
use log;
use mousehop_ipc::{
    AppIdent, AsyncFrontendListener, ClientHandle, ConnectionMode, FrontendEvent, FrontendRequest,
    HostKind, IncomingPeerConfig, IpcError, IpcListenerCreationError, Position, RemoteHostState,
    Status,
};
use mousehop_proto::ProtoEvent;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};
use thiserror::Error;
use tokio::{process::Command, signal, sync::Notify};

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        signal::ctrl_c().await
    }
}

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error(transparent)]
    IpcListen(#[from] IpcListenerCreationError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    ListenError(#[from] ListenerCreationError),
    #[error("failed to load certificate: `{0}`")]
    Certificate(#[from] crypto::Error),
}

pub struct Service {
    /// configuration
    config: Config,
    /// input capture
    capture: Capture,
    /// input emulation
    emulation: Emulation,
    /// dns resolver
    resolver: DnsResolver,
    /// background per-address latency prober. Feeds the GUI's
    /// per-candidate RTT display so the user can compare interfaces on
    /// a multi-homed peer before locking one.
    latency: LatencyProber,
    /// frontend listener
    frontend_listener: AsyncFrontendListener,
    /// authorized public key sha256 fingerprints
    authorized_keys: Arc<RwLock<HashMap<String, IncomingPeerConfig>>>,
    /// Shared mDNS browse cache. Used at DTLS-accept time to
    /// reverse-lookup the connecting peer's IP back to the system
    /// hostname they advertise via Bonjour, so the GUI can show a
    /// human-readable identity in the Incoming Connections list.
    primary_cache: PrimaryCache,
    /// (outgoing) client information
    client_manager: ClientManager,
    /// current port
    port: u16,
    /// the public key fingerprint for (D)TLS
    public_key_fingerprint: String,
    /// Shared spatial workspace (absent file ⇒ legacy Position mode).
    workspace: crate::workspace_state::WorkspaceState,
    /// Outgoing client handle → authenticated peer TLS fingerprint.
    outgoing_peer_fps: HashMap<ClientHandle, String>,
    /// Peer fingerprint → negotiated protocol capabilities (Hello).
    peer_capabilities: HashMap<String, u32>,
    /// notify for pending frontend events
    frontend_event_pending: Notify,
    /// frontend events queued for sending
    pending_frontend_events: VecDeque<FrontendEvent>,
    /// status of input capture (enabled / disabled)
    capture_status: Status,
    /// status of input emulation (enabled / disabled)
    emulation_status: Status,
    /// keep track of registered connections to avoid duplicate barriers
    incoming_conns: HashSet<SocketAddr>,
    /// map from capture handle to connection info
    incoming_conn_info: HashMap<ClientHandle, Incoming>,
    /// Retained peer lock-recovery states, keyed by authenticated certificate
    /// fingerprint so a reconnect on a new source port keeps the same identity.
    remote_host_states: HashMap<String, RemoteHostRecovery>,
    next_trigger_handle: u64,
    /// mDNS-SD service registration + browse. Advertises our primary
    /// interface IP for peer dialers to bias toward; populates
    /// shared `PrimaryCache` (read by `MousehopConnection`) from
    /// peer announcements.
    discovery: Discovery,
    /// Stream of resolved peer advertisements from [`Discovery`]'s
    /// browse task — folded into client candidate sets + interface
    /// labels in the main loop.
    discovery_event_rx: Receiver<DiscoveryEvent>,
    /// Opaque fingerprint of the network the machine is currently on
    /// (default-gateway MAC, or subnet fallback). Drives per-network
    /// lock resolution; recomputed periodically and on interface
    /// changes. `None` when undeterminable (locks then don't apply).
    current_network: Option<String>,
    /// Outgoing connection handle to fan clipboard frames out from
    /// the capture / forwarding paths. Same handle Capture owns;
    /// cloned in `Service::new` so Service can call `send` directly
    /// without routing through the capture session loop.
    conn: MousehopConnection,
    /// Cross-platform clipboard poller. `None` when the platform
    /// clipboard couldn't be opened (headless CI, Wayland session
    /// without compositor support). Service drains it in the main
    /// loop and fans the resulting events out to outgoing clients
    /// whose `clipboard_send` is true (local sync gate).
    clipboard_monitor: Option<ClipboardMonitor>,
    /// Recent forwards keyed on `(originator_fingerprint, hash)`.
    /// Used to break N-peer rebroadcast cycles: when this device
    /// receives a forwarded clipboard frame and would re-fan to
    /// other peers, the entry under (origin, content_hash) blocks
    /// the duplicate. Pruned lazily — entries older than
    /// `RECENT_FORWARD_TTL` are dropped on each clipboard event.
    recent_forwarded: HashMap<(String, u64), Instant>,
    /// Shared with [`ClipboardMonitor`]; mutations to the inner
    /// `HashSet` take effect on the next clipboard poll without
    /// rebuilding the monitor.
    clipboard_suppression: SuppressionList,
    /// Per-client count of consecutive probe observations where a
    /// substantially-faster candidate beat the active path, gating the
    /// `Fastest`-mode auto-upgrade so noise can't trigger a switch.
    fastest_streak: HashMap<ClientHandle, u8>,
}

/// Consecutive probe observations a faster candidate must win before
/// `Fastest` mode actually switches to it. With the ~5 s probe cadence
/// this is ~15 s of sustained advantage — long enough that a transient
/// latency dip never causes a flap.
const FASTEST_UPGRADE_STREAK: u8 = 3;

const RECENT_FORWARD_TTL: Duration = Duration::from_secs(1);

fn clipboard_hash(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

#[derive(Debug)]
struct Incoming {
    fingerprint: String,
    addr: SocketAddr,
    session: ListenerSession,
    pos: Position,
}

#[derive(Clone, Debug)]
struct RemoteHostRecovery {
    addr: SocketAddr,
    state: RemoteHostState,
}

fn mark_locked_remote_host_unavailable(
    states: &mut HashMap<String, RemoteHostRecovery>,
    addr: SocketAddr,
) -> Option<(String, SocketAddr)> {
    states
        .iter_mut()
        .find(|(_, recovery)| recovery.addr == addr && recovery.state == RemoteHostState::Locked)
        .map(|(fingerprint, recovery)| {
            recovery.state = RemoteHostState::Unavailable;
            (fingerprint.clone(), recovery.addr)
        })
}

fn record_remote_host_state(
    states: &mut HashMap<String, RemoteHostRecovery>,
    fingerprint: &str,
    addr: SocketAddr,
    state: RemoteHostState,
) -> bool {
    if state == RemoteHostState::Unlocked {
        return states.remove(fingerprint).is_some();
    }
    let changed = states
        .get(fingerprint)
        .is_none_or(|recovery| recovery.addr != addr || recovery.state != state);
    states.insert(fingerprint.to_owned(), RemoteHostRecovery { addr, state });
    changed
}

impl Service {
    pub async fn new(config: Config) -> Result<Self, ServiceError> {
        let client_manager = ClientManager::default();
        for client in config.clients() {
            client_manager.add_with_config(client);
        }

        // load certificate
        let cert = crypto::load_or_generate_key_and_cert(config.cert_path())?;
        let public_key_fingerprint = crypto::certificate_fingerprint(&cert);

        // create frontend communication adapter, exit if already running
        let frontend_listener = AsyncFrontendListener::new().await?;

        let authorized_keys = Arc::new(RwLock::new(config.authorized_fingerprints()));
        // listener + connection. The primary-IP cache is owned by
        // the dialer side so its references survive Discovery
        // toggles; Discovery writes peer hints into it as browse
        // events arrive.
        let listener =
            MousehopListener::new(config.port(), cert.clone(), authorized_keys.clone()).await?;
        let primary_cache: PrimaryCache = Default::default();
        let conn =
            MousehopConnection::new(cert.clone(), client_manager.clone(), primary_cache.clone());

        // input capture + emulation
        let capture_backend = config.capture_backend().map(|b| b.into());
        let conn_for_service = conn.sender_clone();
        let teleport_fx = mousehop_fx::create();
        let capture = Capture::new(
            capture_backend,
            conn,
            config.release_bind(),
            config.release_threshold_px(),
            teleport_fx.clone(),
        );
        let emulation_backend = config.emulation_backend().map(|b| b.into());
        let emulation = Emulation::new(emulation_backend, listener, teleport_fx);
        // Push the persisted authorized-peers table into the receive
        // pipeline so per-peer post-processing is applied from the
        // first incoming packet.
        emulation.set_incoming_peers(authorized_keys.read().expect("lock").clone());
        // Clipboard receive is gated by outgoing clients with
        // `clipboard_send` — push the initial allow lists now.
        {
            let (fps, ips) = client_manager.clipboard_sync_allow();
            emulation.set_clipboard_sync_allow(fps, ips);
        }

        // create dns resolver
        let resolver = DnsResolver::new()?;

        // background latency prober — pulls candidate addresses from
        // the (shared) client manager itself, so no targets need to be
        // pushed in as clients/DNS change.
        let latency = LatencyProber::new(client_manager.clone());

        let port = config.port();
        let (discovery_event_tx, discovery_event_rx) = channel();
        let discovery = Discovery::new(
            port,
            config.mdns_discovery(),
            primary_cache.clone(),
            discovery_event_tx,
        );
        // Resolve the lock (if any) for the network we boot on, before
        // the first dial, so a locked client connects on the right
        // interface immediately.
        let current_network = current_network_id();
        for handle in client_manager.registered_clients() {
            client_manager.recompute_active_lock(handle, current_network.as_deref());
        }
        // ClipboardMonitor is best-effort: a headless CI environment
        // or a Wayland session without compositor support yields a
        // permanent error here. We log and proceed without clipboard
        // sync rather than tying daemon startup to clipboard
        // availability.
        let clipboard_suppression: SuppressionList = {
            let host = HostKind::current();
            let initial: HashSet<AppIdent> = config
                .clipboard_suppression()
                .host()
                .iter()
                .cloned()
                .map(|s| host.make_ident(s))
                .collect();
            Arc::new(std::sync::Mutex::new(initial))
        };
        let clipboard_monitor =
            match ClipboardMonitor::with_suppression(clipboard_suppression.clone()) {
                Ok(m) => Some(m),
                Err(e) => {
                    log::warn!("clipboard monitor unavailable: {e}; clipboard sync disabled");
                    None
                }
            };
        let mut workspace = crate::workspace_state::WorkspaceState::new(
            config.config_dir(),
            public_key_fingerprint.clone(),
        );
        if let Err(e) = workspace.load_from_disk() {
            log::warn!("workspace.toml load failed: {e}; starting without shared layout");
        }

        let service = Self {
            config,
            capture,
            emulation,
            frontend_listener,
            resolver,
            latency,
            authorized_keys,
            primary_cache,
            public_key_fingerprint,
            workspace,
            outgoing_peer_fps: Default::default(),
            peer_capabilities: Default::default(),
            client_manager,
            frontend_event_pending: Default::default(),
            port,
            pending_frontend_events: Default::default(),
            capture_status: Default::default(),
            emulation_status: Default::default(),
            incoming_conn_info: Default::default(),
            incoming_conns: Default::default(),
            remote_host_states: Default::default(),
            next_trigger_handle: 0,
            discovery,
            discovery_event_rx,
            current_network,
            conn: conn_for_service,
            clipboard_monitor,
            recent_forwarded: HashMap::new(),
            clipboard_suppression,
            fastest_streak: HashMap::new(),
        };
        Ok(service)
    }

    pub async fn run(&mut self) -> Result<(), ServiceError> {
        let active = self.client_manager.active_clients();
        for handle in active.iter() {
            // small hack: `activate_client()` checks, if the client
            // is already active in client_manager and does not create a
            // capture barrier in that case so we have to deactivate it first
            self.client_manager.deactivate_client(*handle);
        }

        for handle in active {
            self.activate_client(handle);
        }

        // Periodic refresh of the Discovery service registration so
        // its TXT record stays accurate when the OS-preferred
        // interface (default route) changes — e.g. user switches
        // off Wi-Fi and Mac falls back to Ethernet. Cheap: at most
        // one re-publish every 30s, and a no-op when the primary
        // hasn't moved. `Skip` so a long suspend doesn't backlog-
        // burst on resume.
        let mut discovery_refresh_tick = tokio::time::interval(Duration::from_secs(30));
        discovery_refresh_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // skip the immediate-fire of the first tick — Discovery
        // already published once at startup
        discovery_refresh_tick.tick().await;

        loop {
            tokio::select! {
                request = self.frontend_listener.next() => self.handle_frontend_request(request).await,
                _ = self.frontend_event_pending.notified() => self.handle_frontend_pending().await,
                event = self.emulation.event() => self.handle_emulation_event(event).await,
                event = self.capture.event() => self.handle_capture_event(event).await,
                event = self.resolver.event() => self.handle_resolver_event(event).await,
                result = self.latency.event() => self.handle_probe_result(result).await,
                event = recv_discovery(&mut self.discovery_event_rx) => {
                    self.handle_discovery_event(event).await
                }
                _ = self.config.changed() => self.handle_config_change().await,
                _ = discovery_refresh_tick.tick() => self.on_discovery_refresh().await,
                event = recv_clipboard(&mut self.clipboard_monitor) => {
                    self.handle_local_clipboard_event(event).await;
                }
                result = shutdown_signal() => break result?,
            }
        }

        log::info!("terminating service ...");
        log::debug!("terminating capture ...");
        self.capture.terminate().await;
        log::debug!("terminating emulation ...");
        self.emulation.terminate().await;
        log::debug!("terminating dns resolver ...");
        self.resolver.terminate().await;
        log::debug!("terminating latency prober ...");
        self.latency.terminate().await;

        Ok(())
    }

    async fn handle_frontend_request(
        &mut self,
        request: Option<Result<FrontendRequest, IpcError>>,
    ) {
        let request = match request.expect("frontend listener closed") {
            Ok(r) => r,
            Err(e) => return log::error!("error receiving request: {e}"),
        };
        match request {
            FrontendRequest::Activate(handle, active) => {
                self.set_client_active(handle, active);
                self.save_config().await;
            }
            FrontendRequest::Connect(handle) => {
                log::info!("frontend requested eager connect for client {handle}");
                self.resolve(handle);
                let started = self.conn.connect_handle(handle).await;
                if !started {
                    log::debug!(
                        "client {handle}: eager connect deferred by retry gate; \
                         will dial when candidates change or backoff elapses"
                    );
                }
            }
            FrontendRequest::AuthorizeKey(desc, fp) => {
                self.add_authorized_key(desc, fp);
                self.save_config().await;
            }
            FrontendRequest::ChangePort(port) => self.change_port(port),
            FrontendRequest::Create => {
                self.add_client();
                self.save_config().await;
            }
            FrontendRequest::Delete(handle) => {
                self.remove_client(handle).await;
                self.save_config().await;
            }
            FrontendRequest::EnableCapture => self.capture.reenable(),
            FrontendRequest::EnableEmulation => self.emulation.reenable(),
            FrontendRequest::Enumerate() => self.enumerate(),
            FrontendRequest::UpdateFixIps(handle, fix_ips) => {
                self.conn.reset_handle(handle).await;
                self.update_fix_ips(handle, fix_ips);
                self.save_config().await;
            }
            FrontendRequest::UpdateHostname(handle, host) => {
                self.conn.reset_handle(handle).await;
                self.update_hostname(handle, host);
                self.save_config().await;
            }
            FrontendRequest::UpdatePort(handle, port) => {
                self.conn.reset_handle(handle).await;
                self.update_port(handle, port);
                self.save_config().await;
            }
            FrontendRequest::UpdatePosition(handle, pos) => {
                self.update_pos(handle, pos);
                self.save_config().await;
            }
            FrontendRequest::ResolveDns(handle) => self.resolve(handle),
            FrontendRequest::Sync => self.sync_frontend(),
            FrontendRequest::RemoveAuthorizedKey(key) => {
                self.remove_authorized_key(key);
                self.save_config().await;
            }
            FrontendRequest::UpdateEnterHook(handle, enter_hook) => {
                self.update_enter_hook(handle, enter_hook)
            }
            FrontendRequest::SaveConfiguration => self.save_config().await,
            FrontendRequest::SetReleaseThreshold(threshold) => {
                self.config.set_release_threshold_px(threshold);
                self.capture.set_release_threshold(threshold);
                self.notify_frontend(FrontendEvent::ReleaseThreshold(threshold));
                self.save_config().await;
            }
            FrontendRequest::SetReleaseBind(bind) => {
                self.config.set_release_bind(bind);
                let canonical = self.config.release_bind();
                self.capture.set_release_bind(canonical.clone());
                self.notify_frontend(FrontendEvent::ReleaseBind(canonical));
                self.save_config().await;
            }
            FrontendRequest::SetIncomingPeerNaturalScroll(fp, natural_scroll) => {
                self.set_incoming_peer_natural_scroll(fp, natural_scroll);
                self.save_config().await;
            }
            FrontendRequest::SetIncomingPeerSensitivity(fp, sensitivity) => {
                self.set_incoming_peer_sensitivity(fp, sensitivity);
                self.save_config().await;
            }
            FrontendRequest::SetMdnsDiscovery(enabled) => {
                self.config.set_mdns_discovery(enabled);
                self.discovery.set_enabled(enabled);
                self.notify_frontend(FrontendEvent::MdnsDiscovery(enabled));
                self.save_config().await;
            }
            FrontendRequest::SetClientClipboardSend(handle, enabled) => {
                if self.client_manager.set_clipboard_send(handle, enabled) {
                    // broadcast_client refreshes the receive allow list.
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::SetClientKeyMap(handle, key_map) => {
                if self.client_manager.set_key_map(handle, key_map.clone()) {
                    self.capture.set_key_map(handle, key_map);
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::SetClientRequireCrossingModifier(handle, required) => {
                if self
                    .client_manager
                    .set_require_crossing_modifier(handle, required)
                {
                    let modifier = self.client_manager.required_crossing_modifier(handle);
                    self.capture.set_crossing_modifier(handle, modifier);
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::SetClientCrossingModifier(handle, modifier) => {
                if self.client_manager.set_crossing_modifier(handle, modifier) {
                    let modifier = self.client_manager.required_crossing_modifier(handle);
                    self.capture.set_crossing_modifier(handle, modifier);
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::SetConnectionMode(handle, mode) => {
                // Resolve the live network first: the user is acting on a
                // connected machine, so a stale cached `None` (from a
                // transient blip) must not leave this network's lock in
                // place to silently re-activate later.
                self.refresh_network().await;
                let net = self.current_network.clone();
                if self.client_manager.set_mode(handle, mode, net.as_deref()) {
                    // The mode change may have cleared this network's
                    // lock; re-resolve and re-dial so the new policy
                    // takes effect immediately.
                    self.client_manager
                        .recompute_active_lock(handle, net.as_deref());
                    self.conn.reset_handle(handle).await;
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::SetNetworkLock(handle, ip) => {
                // Resolve the live network first (see SetConnectionMode).
                self.refresh_network().await;
                let Some(net) = self.current_network.clone() else {
                    log::warn!("cannot lock client {handle}: current network unknown");
                    return;
                };
                if self.client_manager.set_network_lock(handle, &net, ip) {
                    self.client_manager
                        .recompute_active_lock(handle, Some(&net));
                    // Drop any live connection so the lock takes effect
                    // on the next event instead of waiting for the
                    // current (possibly wrong-interface) path to drop.
                    self.conn.reset_handle(handle).await;
                    self.broadcast_client(handle);
                    self.save_config().await;
                }
            }
            FrontendRequest::AddSuppressedApp(value) => {
                self.add_suppressed_app(value);
                self.save_config().await;
            }
            FrontendRequest::RemoveSuppressedApp(value) => {
                self.remove_suppressed_app(value);
                self.save_config().await;
            }
            FrontendRequest::ListRunningApps => {
                let apps = frontmost_app::list_running_apps();
                self.notify_frontend(FrontendEvent::RunningApps(apps));
            }
            FrontendRequest::GetWorkspace => {
                self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
            }
            FrontendRequest::ApplyWorkspace(ipc) => self.apply_workspace_ipc(ipc).await,
            FrontendRequest::SetWorkspaceAuthority(fp) => self.set_workspace_authority(fp).await,
        }
    }

    fn workspace_ipc(&self) -> mousehop_ipc::WorkspaceIpc {
        use mousehop_ipc::{WorkspaceIpc, WorkspacePlacementIpc, WorkspaceRouteIpc};
        let Some(config) = self.workspace.config() else {
            // Draft from local + known-fp legacy outgoing clients (Position origins).
            let seed = self.legacy_workspace_placements();
            let mut ipc = WorkspaceIpc {
                is_authority: true,
                authority_fingerprint: self.public_key_fingerprint.clone(),
                ..Default::default()
            };
            for p in seed {
                ipc.placements.push(WorkspacePlacementIpc {
                    fingerprint: p.peer_fingerprint.clone(),
                    origin_x: p.origin_in_workspace.0,
                    origin_y: p.origin_in_workspace.1,
                });
                ipc.devices
                    .push(self.workspace_device_ipc(&p.peer_fingerprint));
            }
            return ipc;
        };
        let snapshot = self.workspace.snapshot();
        let routes = snapshot
            .map(|s| {
                s.routes()
                    .iter()
                    .map(|r| WorkspaceRouteIpc {
                        src_fingerprint: r.src_peer.clone(),
                        src_display_id: r.src_display.as_str().to_string(),
                        edge: format!("{:?}", r.src_edge).to_lowercase(),
                        start: r.src_start,
                        end: r.src_end,
                        dst_fingerprint: r.dst_peer.clone(),
                        dst_display_id: r.dst_display.as_str().to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut placements: Vec<WorkspacePlacementIpc> = config
            .placements
            .iter()
            .map(|p| WorkspacePlacementIpc {
                fingerprint: p.peer_fingerprint.clone(),
                origin_x: p.origin_in_workspace.0,
                origin_y: p.origin_in_workspace.1,
            })
            .collect();
        let mut devices: Vec<_> = placements
            .iter()
            .map(|p| self.workspace_device_ipc(&p.fingerprint))
            .collect();
        // Draft extras: known-fp outgoing clients not yet in workspace.toml.
        // Origins from seed assume local at (0,0); offset by the live local placement.
        let local_origin = placements
            .iter()
            .find(|p| p.fingerprint == self.public_key_fingerprint)
            .map(|p| (p.origin_x, p.origin_y))
            .unwrap_or((0, 0));
        let draft_extra = self.legacy_workspace_placements();
        for p in draft_extra {
            if p.peer_fingerprint == self.public_key_fingerprint {
                continue;
            }
            if placements
                .iter()
                .any(|existing| existing.fingerprint == p.peer_fingerprint)
            {
                continue;
            }
            placements.push(WorkspacePlacementIpc {
                fingerprint: p.peer_fingerprint.clone(),
                origin_x: p.origin_in_workspace.0 + local_origin.0,
                origin_y: p.origin_in_workspace.1 + local_origin.1,
            });
            devices.push(self.workspace_device_ipc(&p.peer_fingerprint));
        }
        for fp in self.workspace.topologies().keys() {
            if placements.iter().any(|p| p.fingerprint == *fp) {
                continue;
            }
            let next_y = placements
                .iter()
                .map(|p| p.origin_y)
                .max()
                .unwrap_or(0)
                .saturating_add(1200);
            placements.push(WorkspacePlacementIpc {
                fingerprint: fp.clone(),
                origin_x: 0,
                origin_y: next_y,
            });
            devices.push(self.workspace_device_ipc(fp));
        }
        WorkspaceIpc {
            workspace_id: config.workspace_id.clone(),
            revision: config.revision,
            authority_fingerprint: config.authority_fingerprint.clone(),
            is_authority: self.workspace.is_authority(),
            placements,
            routes,
            devices,
        }
    }

    fn legacy_workspace_placements(&self) -> Vec<input_event::workspace::DevicePlacement> {
        use crate::workspace_legacy::{LegacyOutgoingPeer, seed_legacy_placements};
        let local_topo = self
            .workspace
            .topologies()
            .get(&self.public_key_fingerprint)
            .cloned();
        let mut outgoing = Vec::new();
        for (handle, cfg, state) in self.client_manager.get_client_states() {
            let fp = self
                .outgoing_peer_fps
                .get(&handle)
                .cloned()
                .or_else(|| state.peer_fingerprint.clone());
            let Some(fp) = fp else {
                continue;
            };
            if fp == self.public_key_fingerprint {
                continue;
            }
            let peer_topology = self.workspace.topologies().get(&fp).cloned();
            outgoing.push(LegacyOutgoingPeer {
                fingerprint: fp,
                position: cfg.pos,
                peer_topology,
            });
        }
        seed_legacy_placements(&self.public_key_fingerprint, local_topo.as_ref(), &outgoing)
    }

    fn local_hostname_label(&self) -> Option<String> {
        hostname::get()
            .ok()
            .and_then(|h| h.into_string().ok())
            .filter(|s| !s.is_empty())
    }

    fn outgoing_hostname_for_fp(&self, fingerprint: &str) -> Option<String> {
        for (handle, cfg, state) in self.client_manager.get_client_states() {
            let fp = self
                .outgoing_peer_fps
                .get(&handle)
                .cloned()
                .or_else(|| state.peer_fingerprint.clone());
            if fp.as_deref() == Some(fingerprint) {
                return cfg.hostname.filter(|s| !s.is_empty());
            }
        }
        None
    }

    fn workspace_device_ipc(&self, fingerprint: &str) -> mousehop_ipc::WorkspaceDeviceIpc {
        use crate::workspace_legacy::resolve_workspace_label;
        use mousehop_ipc::{WorkspaceDeviceIpc, WorkspaceDisplayIpc};
        let presence = if fingerprint == self.public_key_fingerprint {
            "local"
        } else if self.workspace.topologies().contains_key(fingerprint) {
            "remote"
        } else {
            "offline"
        };
        let auth = self
            .authorized_keys
            .read()
            .expect("lock")
            .get(fingerprint)
            .cloned();
        let local_host = self.local_hostname_label();
        let outgoing_host = self.outgoing_hostname_for_fp(fingerprint);
        let label = resolve_workspace_label(
            fingerprint,
            &self.public_key_fingerprint,
            local_host.as_deref(),
            outgoing_host.as_deref(),
            auth.as_ref().map(|c| c.description.as_str()),
            auth.as_ref().and_then(|c| c.last_hostname.as_deref()),
        );
        let displays = self
            .workspace
            .topologies()
            .get(fingerprint)
            .map(|topo| {
                topo.displays
                    .iter()
                    .map(|d| {
                        let (x, y) = d.rect.origin();
                        let (width, height) = d.rect.size();
                        WorkspaceDisplayIpc {
                            id: d.id.as_str().to_string(),
                            x,
                            y,
                            width,
                            height,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        WorkspaceDeviceIpc {
            fingerprint: fingerprint.to_string(),
            label,
            presence: presence.into(),
            displays,
        }
    }

    async fn apply_workspace_ipc(&mut self, ipc: mousehop_ipc::WorkspaceIpc) {
        use input_event::workspace::{DevicePlacement, WorkspaceConfig};
        let topologies = topologies_for_apply(self.workspace.topologies(), &ipc);
        let placement_count = ipc.placements.len();
        let config = WorkspaceConfig {
            workspace_id: if ipc.workspace_id.is_empty() {
                "default".into()
            } else {
                ipc.workspace_id.clone()
            },
            revision: ipc.revision,
            authority_fingerprint: self.public_key_fingerprint.clone(),
            placements: ipc
                .placements
                .iter()
                .map(|p| DevicePlacement {
                    peer_fingerprint: p.fingerprint.clone(),
                    origin_in_workspace: (p.origin_x, p.origin_y),
                })
                .collect(),
        };
        match self
            .workspace
            .apply_local_with_topologies(config, &topologies)
        {
            Ok(()) => {
                let rev = self.workspace.config().map(|c| c.revision).unwrap_or(0);
                log::info!(
                    "applied workspace id={} revision={rev} placements={placement_count}",
                    self.workspace
                        .config()
                        .map(|c| c.workspace_id.as_str())
                        .unwrap_or("?")
                );
                self.push_spatial_routing();
                if self.sync_client_positions_from_workspace() {
                    self.save_config().await;
                }
                self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
                self.publish_workspace_to_peers().await;
            }
            Err(e) => {
                log::warn!("apply workspace failed: {e}");
                self.notify_frontend(FrontendEvent::WorkspaceValidationError(e.to_string()));
            }
        }
    }

    async fn set_workspace_authority(&mut self, fp: String) {
        let fp = if fp == "self" || fp.is_empty() {
            self.public_key_fingerprint.clone()
        } else {
            fp
        };
        if let Some(mut config) = self.workspace.config().cloned() {
            config.authority_fingerprint = fp;
            config.revision = config.revision.saturating_add(1);
            match self.workspace.apply_local(config) {
                Ok(()) => {
                    self.push_spatial_routing();
                    self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
                    self.publish_workspace_to_peers().await;
                }
                Err(e) => {
                    self.notify_frontend(FrontendEvent::WorkspaceValidationError(e.to_string()))
                }
            }
        } else {
            let seed = self.legacy_workspace_placements();
            match self.workspace.ensure_authority_workspace("default", seed) {
                Ok(()) => {
                    self.push_spatial_routing();
                    self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
                    self.publish_workspace_to_peers().await;
                }
                Err(e) => {
                    self.notify_frontend(FrontendEvent::WorkspaceValidationError(e.to_string()))
                }
            }
        }
    }

    fn push_spatial_routing(&self) {
        use std::sync::Arc;
        let snapshot = self.workspace.snapshot().cloned().map(Arc::new);
        let mut peer_fingerprints = self.outgoing_peer_fps.clone();
        for (handle, incoming) in &self.incoming_conn_info {
            peer_fingerprints.insert(*handle, incoming.fingerprint.clone());
        }
        self.capture.set_spatial_routing(
            self.public_key_fingerprint.clone(),
            peer_fingerprints,
            snapshot,
        );
    }

    /// Authority publishes the current workspace snapshot to capable peers.
    async fn publish_workspace_to_peers(&mut self) {
        if !self.workspace.is_authority() {
            log::info!("workspace publish skipped: not authority");
            return;
        }
        let chunks = match self.workspace.publish_chunks() {
            Ok(c) => c,
            Err(e) => {
                log::info!("workspace publish skipped: {e}");
                return;
            }
        };
        if chunks.is_empty() {
            log::info!("workspace publish skipped: no chunks");
            return;
        }
        // Outgoing DTLS sessions.
        let mut skipped_no_addr = 0u32;
        let mut skipped_no_fp = 0u32;
        let mut skipped_no_cap = 0u32;
        let targets: Vec<ClientHandle> = self
            .client_manager
            .get_client_states()
            .into_iter()
            .filter_map(|(handle, _cfg, state)| {
                if state.active_addr.is_none() {
                    skipped_no_addr += 1;
                    return None;
                }
                let Some(fp) = self.outgoing_peer_fps.get(&handle) else {
                    skipped_no_fp += 1;
                    return None;
                };
                if !crate::workspace_state::WorkspaceState::peer_supports_shared(
                    self.peer_capabilities.get(fp).copied().unwrap_or(0),
                ) {
                    skipped_no_cap += 1;
                    return None;
                }
                Some(handle)
            })
            .collect();
        log::info!(
            "workspace publish: {} chunk(s) → {} outgoing target(s) \
             (skipped: no_addr={skipped_no_addr}, no_fp={skipped_no_fp}, no_cap={skipped_no_cap})",
            chunks.len(),
            targets.len(),
        );
        for handle in targets {
            for chunk in &chunks {
                if let Err(e) = self.conn.send(chunk.clone(), handle).await {
                    log::warn!("workspace chunk to client {handle}: {e}");
                }
            }
        }
        // Incoming listen-side peers.
        self.emulation.broadcast_proto(chunks);
    }

    /// Align legacy capture `Position` with workspace adjacency for each
    /// placed outgoing peer. Returns `true` when any Position changed so the
    /// caller can persist `config.toml`.
    fn sync_client_positions_from_workspace(&mut self) -> bool {
        use input_event::display::DisplayEdge;
        let Some(snapshot) = self.workspace.snapshot().cloned() else {
            return false;
        };
        let local = self.public_key_fingerprint.clone();
        let mut peers: HashMap<ClientHandle, String> = self.outgoing_peer_fps.clone();
        for (handle, _cfg, state) in self.client_manager.get_client_states() {
            if let Some(fp) = state.peer_fingerprint {
                peers.entry(handle).or_insert(fp);
            }
        }
        let mut changed = false;
        for (handle, fp) in peers {
            let Some(edge) = snapshot.dominant_exit_edge(&local, &fp) else {
                continue;
            };
            let pos = match edge {
                DisplayEdge::Left => Position::Left,
                DisplayEdge::Right => Position::Right,
                DisplayEdge::Top => Position::Top,
                DisplayEdge::Bottom => Position::Bottom,
            };
            if self.client_manager.get_pos(handle) != Some(pos) {
                log::info!(
                    "workspace adjacency: syncing client {handle} Position → {pos} (peer {fp})"
                );
                self.update_pos(handle, pos);
                changed = true;
            }
        }
        changed
    }

    /// Push our local IdentifiedTopology to an outgoing peer that negotiated
    /// shared workspace (listen side already does this; dialer did not).
    async fn push_local_topology_to_handle(&mut self, handle: ClientHandle) {
        let Some(topology) = self
            .workspace
            .topologies()
            .get(&self.public_key_fingerprint)
            .cloned()
        else {
            log::debug!(
                "client {handle}: no local topology cached yet; will push when LocalTopology lands"
            );
            return;
        };
        let event = ProtoEvent::IdentifiedTopology {
            epoch: topology.epoch,
            generation: topology.generation,
            topology,
        };
        if let Err(e) = self.conn.send(event, handle).await {
            log::debug!("client {handle}: IdentifiedTopology send failed: {e}");
        } else {
            log::info!("client {handle}: pushed local IdentifiedTopology");
        }
    }

    /// Fan local topology out to every outgoing peer with CAP_SHARED_WORKSPACE.
    async fn push_local_topology_to_capable_peers(&mut self) {
        let handles: Vec<ClientHandle> = self
            .outgoing_peer_fps
            .iter()
            .filter_map(|(handle, fp)| {
                crate::workspace_state::WorkspaceState::peer_supports_shared(
                    self.peer_capabilities.get(fp).copied().unwrap_or(0),
                )
                .then_some(*handle)
            })
            .collect();
        for handle in handles {
            self.push_local_topology_to_handle(handle).await;
        }
    }

    fn note_outgoing_peer_fingerprint(&mut self, handle: ClientHandle, fingerprint: String) {
        self.outgoing_peer_fps.insert(handle, fingerprint.clone());
        self.client_manager
            .set_peer_fingerprint(handle, Some(fingerprint));
        // broadcast_client refreshes the receive allow list with the
        // newly learned fingerprint.
        self.broadcast_client(handle);
        self.push_spatial_routing();
        self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
    }

    /// Push local clipboard-sync allow lists (fingerprints + IPs of
    /// outgoing clients with `clipboard_send`) into the listen path.
    fn push_clipboard_sync_allow(&self) {
        let (fps, ips) = self.client_manager.clipboard_sync_allow();
        self.emulation.set_clipboard_sync_allow(fps, ips);
    }

    fn note_peer_capabilities(&mut self, fingerprint: &str, capabilities: u32) {
        self.peer_capabilities
            .insert(fingerprint.to_string(), capabilities);
    }

    async fn apply_peer_topology(
        &mut self,
        fingerprint: String,
        topology: input_event::workspace::LocalTopology,
    ) {
        match self.workspace.set_topology(fingerprint, topology) {
            Ok(()) => {
                self.push_spatial_routing();
                // Routes may appear once both topologies are known — sync
                // Position then so edge-cross barriers match the canvas.
                if self.sync_client_positions_from_workspace() {
                    self.save_config().await;
                }
                self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
            }
            Err(e) => log::warn!("workspace topology update failed: {e}"),
        }
    }

    async fn ingest_workspace_chunk(
        &mut self,
        publisher_fingerprint: &str,
        revision: u64,
        index: u8,
        count: u8,
        data: Vec<u8>,
    ) {
        // Followers that Applied locally become self-authority and would
        // otherwise reject the controller forever. Allow takeover when we
        // have no outbound peers (typical Mac listen-only role).
        let allow_takeover = self.outgoing_peer_fps.is_empty();
        match self.workspace.ingest_chunk(
            publisher_fingerprint,
            revision,
            index,
            count,
            data,
            allow_takeover,
        ) {
            Ok(Some(rev)) => {
                log::info!("workspace ingest accepted revision={rev} from {publisher_fingerprint}");
                self.push_spatial_routing();
                if self.sync_client_positions_from_workspace() {
                    self.save_config().await;
                }
                self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
                let ack = ProtoEvent::WorkspaceAck { revision: rev };
                if let Some((&handle, _)) = self
                    .outgoing_peer_fps
                    .iter()
                    .find(|(_, fp)| fp.as_str() == publisher_fingerprint)
                {
                    let _ = self.conn.send(ack.clone(), handle).await;
                }
                self.emulation
                    .reply_proto_to_fingerprint(publisher_fingerprint.to_string(), ack);
            }
            Ok(None) => {}
            Err(crate::workspace_state::WorkspaceStateError::Unauthorized(fp)) => {
                log::warn!(
                    "workspace chunk ingest: unauthorized publisher {fp} \
                     (local authority={:?}; clear local Layout authority or \
                     re-Apply from the controller)",
                    self.workspace
                        .config()
                        .map(|c| c.authority_fingerprint.as_str())
                );
                self.notify_frontend(FrontendEvent::WorkspaceValidationError(format!(
                    "ignored Layout from {fp}: this device is still Layout authority. \
                     Open Layout here and clear authority, or Apply again from the controller."
                )));
            }
            Err(e) => log::warn!("workspace chunk ingest: {e}"),
        }
    }

    fn add_suppressed_app(&mut self, value: String) {
        let value = value.trim().to_owned();
        if value.is_empty() {
            return;
        }
        let mut suppression = self.config.clipboard_suppression();
        let host = suppression.host_mut();
        if !host.iter().any(|v| v.eq_ignore_ascii_case(&value)) {
            host.push(value);
        }
        self.commit_suppression(suppression);
    }

    fn remove_suppressed_app(&mut self, value: String) {
        let mut suppression = self.config.clipboard_suppression();
        suppression
            .host_mut()
            .retain(|v| !v.eq_ignore_ascii_case(&value));
        self.commit_suppression(suppression);
    }

    /// Persist the per-OS struct, refresh the runtime `HashSet`
    /// shared with [`ClipboardMonitor`], and push the host slot to
    /// the GUI. Centralized so add/remove can't drift apart.
    fn commit_suppression(&mut self, suppression: mousehop_ipc::ClipboardSuppression) {
        let host = HostKind::current();
        let host_list = suppression.host().clone();
        {
            let mut guard = self.clipboard_suppression.lock().expect("lock");
            guard.clear();
            for s in &host_list {
                guard.insert(host.make_ident(s.clone()));
            }
        }
        self.config.set_clipboard_suppression(suppression);
        self.notify_frontend(FrontendEvent::SuppressedAppsUpdated(host_list));
    }

    /// Refresh `last_addr` / `last_hostname` for the authorized-peer
    /// entry matching `fingerprint` whenever a DTLS connect lands.
    /// Hostname comes from a reverse-lookup against the mDNS
    /// `hostname → primary_ip` cache; falls through to addr-only
    /// if discovery isn't running on either end or the peer's
    /// announced primary differs from the IP it actually connected
    /// from. Persists the update so the GUI keeps a useful
    /// identification across restarts.
    async fn update_incoming_peer_address(&mut self, addr: SocketAddr, fingerprint: &str) {
        let ip = addr.ip().to_string();
        let hostname = self.lookup_hostname_for_ip(addr.ip());
        // Scope the write guard to this block: `save_config().await`
        // below must not run while the non-async RwLock is held, or
        // the lock would span a suspension point. The block yields
        // the cloned snapshot and drops the guard before the await.
        let snapshot = {
            let mut keys = self.authorized_keys.write().expect("lock");
            let Some(peer) = keys.get_mut(fingerprint) else {
                return; // unauthorized peer; nothing to update
            };
            let mut changed = peer.last_addr.as_deref() != Some(&ip);
            if changed {
                peer.last_addr = Some(ip);
            }
            if let Some(h) = hostname {
                if peer.last_hostname.as_deref() != Some(h.as_str()) {
                    peer.last_hostname = Some(h);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
            keys.clone()
        };
        // No need to push to InputEmulation — last_addr/last_hostname
        // are display-only; per-pair scroll/sensitivity is unaffected.
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(snapshot));
        self.save_config().await;
    }

    fn lookup_hostname_for_ip(&self, target: std::net::IpAddr) -> Option<String> {
        self.primary_cache
            .borrow()
            .iter()
            .find_map(|(host, ip)| (*ip == target).then(|| host.clone()))
    }

    fn set_incoming_peer_natural_scroll(&mut self, fingerprint: String, natural_scroll: bool) {
        if let Some(peer) = self
            .authorized_keys
            .write()
            .expect("lock")
            .get_mut(&fingerprint)
        {
            peer.natural_scroll = natural_scroll;
        }
        let keys = self.authorized_keys.read().expect("lock").clone();
        self.emulation.set_incoming_peers(keys.clone());
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(keys));
    }

    fn set_incoming_peer_sensitivity(&mut self, fingerprint: String, sensitivity: f64) {
        if let Some(peer) = self
            .authorized_keys
            .write()
            .expect("lock")
            .get_mut(&fingerprint)
        {
            peer.mouse_sensitivity = sensitivity;
        }
        let keys = self.authorized_keys.read().expect("lock").clone();
        self.emulation.set_incoming_peers(keys.clone());
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(keys));
    }

    async fn save_config(&mut self) {
        let clients = self.client_manager.clients();
        let clients = clients
            .into_iter()
            .map(|(c, s)| ConfigClient {
                ips: HashSet::from_iter(c.fix_ips),
                hostname: c.hostname,
                port: c.port,
                pos: c.pos,
                active: s.active,
                enter_hook: c.cmd,
                mode: c.mode,
                network_locks: c.network_locks,
                clipboard_send: c.clipboard_send,
                key_map: c.key_map,
                require_crossing_modifier: c.require_crossing_modifier,
                crossing_modifier: c.crossing_modifier,
            })
            .collect();
        self.config.set_clients(clients);
        let authorized_keys = self.authorized_keys.read().expect("lock").clone();
        self.config.set_authorized_keys(authorized_keys);
        if let Err(e) = self.config.write_back().await {
            log::warn!("failed to write config: {e}");
        }
    }

    async fn handle_config_change(&mut self) {
        for h in self.client_manager.registered_clients() {
            self.remove_client(h).await;
        }
        for c in self.config.clients() {
            let handle = self.client_manager.add_with_config(c);
            log::info!("added client {handle}");
            let (c, s) = self.client_manager.get_state(handle).unwrap();
            if s.active {
                self.client_manager.deactivate_client(handle);
                self.activate_client(handle);
            }
            self.notify_frontend(FrontendEvent::Created(handle, c, s));
        }
        let release_bind = self.config.release_bind();
        self.capture.set_release_bind(release_bind);
        let release_threshold = self.config.release_threshold_px();
        self.capture.set_release_threshold(release_threshold);
        self.notify_frontend(FrontendEvent::ReleaseThreshold(release_threshold));
        let authorized_keys = self.config.authorized_fingerprints();
        self.authorized_keys
            .write()
            .unwrap()
            .clone_from(&authorized_keys);
        self.emulation.set_incoming_peers(authorized_keys);
        self.push_clipboard_sync_allow();
        self.sync_frontend();
    }

    async fn handle_frontend_pending(&mut self) {
        while let Some(event) = self.pending_frontend_events.pop_front() {
            self.frontend_listener.broadcast(event).await;
        }
    }

    async fn handle_emulation_event(&mut self, event: EmulationEvent) {
        match event {
            EmulationEvent::ConnectionAttempt { fingerprint } => {
                self.notify_frontend(FrontendEvent::ConnectionAttempt { fingerprint });
            }
            EmulationEvent::Entered {
                addr,
                session,
                pos,
                fingerprint,
            } => {
                // check if already registered
                if !self.incoming_conns.contains(&addr) {
                    self.add_incoming(addr, session, pos, fingerprint.clone());
                    self.notify_frontend(FrontendEvent::DeviceEntered {
                        fingerprint,
                        addr,
                        pos,
                    });
                } else {
                    self.update_incoming(addr, session, pos, fingerprint);
                }
            }
            EmulationEvent::Disconnected { addr, session } => {
                if self
                    .incoming_session(addr)
                    .is_some_and(|current| current != session)
                {
                    log::debug!(
                        "ignoring disconnect for stale inbound session {session} from {addr}"
                    );
                    return;
                }
                self.mark_remote_host_unavailable(addr);
                if let Some(addr) = self.remove_incoming(addr, session) {
                    self.notify_frontend(FrontendEvent::IncomingDisconnected(addr));
                }
            }
            EmulationEvent::PortChanged(port) => match port {
                Ok(port) => {
                    self.port = port;
                    self.discovery.set_port(port);
                    self.notify_frontend(FrontendEvent::PortChanged(port, None));
                }
                Err(e) => self
                    .notify_frontend(FrontendEvent::PortChanged(self.port, Some(format!("{e}")))),
            },
            EmulationEvent::EmulationDisabled => {
                self.emulation_status = Status::Disabled;
                self.notify_frontend(FrontendEvent::EmulationStatus(self.emulation_status));
            }
            EmulationEvent::EmulationEnabled => {
                self.emulation_status = Status::Enabled;
                self.notify_frontend(FrontendEvent::EmulationStatus(self.emulation_status));
            }
            EmulationEvent::ReleaseNotify(completion) => {
                self.capture.release_for_handover(completion)
            }
            EmulationEvent::Connected {
                addr,
                session,
                fingerprint,
            } => {
                // Accept itself replaces an inbound transport generation. If
                // the previous generation had already created a return
                // barrier, retire it now rather than waiting for the new peer
                // to cross. The replacement may disconnect before Entered,
                // in which case retaining the old session would make its
                // terminal event look stale forever.
                if let Some(previous_session) = self
                    .incoming_session(addr)
                    .filter(|previous| *previous != session)
                {
                    if self.remove_incoming(addr, previous_session).is_some() {
                        self.notify_frontend(FrontendEvent::IncomingDisconnected(addr));
                    }
                }
                self.update_incoming_peer_address(addr, &fingerprint).await;
                if let Some(recovery) = self.remote_host_states.get_mut(&fingerprint) {
                    recovery.addr = addr;
                }
                self.notify_frontend(FrontendEvent::DeviceConnected { addr, fingerprint });
            }
            EmulationEvent::PeerHello { addr, commit } => {
                // Map the peer's source addr back to its client handle
                // and stamp the commit. Skip if we don't have an
                // outgoing client configured for this peer (incoming-
                // only setup) — there's nowhere to display the version
                // in that case anyway.
                if let Some(handle) = self.client_manager.get_client(addr) {
                    self.client_manager.set_peer_commit(handle, Some(commit));
                    self.broadcast_client(handle);
                }
            }
            EmulationEvent::RemoteHostState {
                addr,
                fingerprint,
                state,
            } => {
                let state = match state {
                    mousehop_proto::HostInputState::Locked => RemoteHostState::Locked,
                    mousehop_proto::HostInputState::Unlocked => RemoteHostState::Unlocked,
                };
                let changed = record_remote_host_state(
                    &mut self.remote_host_states,
                    &fingerprint,
                    addr,
                    state,
                );
                if changed {
                    self.notify_frontend(FrontendEvent::RemoteHostState {
                        fingerprint,
                        addr,
                        state,
                    });
                }
            }
            EmulationEvent::ClipboardReceived {
                addr,
                from_fingerprint,
                content,
            } => {
                self.handle_clipboard_received(addr, from_fingerprint, content)
                    .await;
            }
            EmulationEvent::LocalTopology { topology } => {
                self.apply_peer_topology(self.public_key_fingerprint.clone(), topology)
                    .await;
                self.push_local_topology_to_capable_peers().await;
            }
            EmulationEvent::PeerTopology {
                fingerprint,
                topology,
            } => {
                self.apply_peer_topology(fingerprint, topology).await;
            }
            EmulationEvent::PeerCapabilities {
                fingerprint,
                capabilities,
            } => {
                self.note_peer_capabilities(&fingerprint, capabilities);
                if crate::workspace_state::WorkspaceState::peer_supports_shared(capabilities)
                    && self.workspace.is_authority()
                {
                    self.publish_workspace_to_peers().await;
                }
            }
            EmulationEvent::WorkspaceChunk {
                fingerprint,
                revision,
                index,
                count,
                data,
            } => {
                self.ingest_workspace_chunk(&fingerprint, revision, index, count, data)
                    .await;
            }
        }
    }

    /// Local clipboard change picked up by the polling
    /// [`ClipboardMonitor`]. Stamp the originator fingerprint on the
    /// wire frame and fan out to every active outgoing client whose
    /// `clipboard_send` is true. Records `(self_fp, hash)` in
    /// `recent_forwarded` so a later forwarded copy of the same
    /// content (re-arriving via another peer in an N-peer ring)
    /// won't be redundantly re-broadcast.
    async fn handle_local_clipboard_event(&mut self, event: Option<input_capture::CaptureEvent>) {
        let Some(event) = event else {
            return;
        };
        let input_capture::CaptureEvent::Input(InputEvent::Clipboard(ClipboardEvent::Text(
            content,
        ))) = event
        else {
            return;
        };
        let targets = self.client_manager.clipboard_send_targets();
        if targets.is_empty() {
            log::trace!(
                "clipboard captured locally ({} bytes) but no peer has clipboard_send=true; skipping fan-out",
                content.len()
            );
            return;
        }
        let from_fingerprint = self.public_key_fingerprint.clone();
        let hash = clipboard_hash(&content);
        self.prune_recent_forwarded();
        self.recent_forwarded
            .insert((from_fingerprint.clone(), hash), Instant::now());
        log::info!(
            "broadcasting local clipboard ({} bytes) to {} peer(s)",
            content.len(),
            targets.len()
        );
        for handle in targets {
            let event = ProtoEvent::Clipboard {
                from_fingerprint: from_fingerprint.clone(),
                content: content.clone(),
            };
            if let Err(e) = self.conn.send(event, handle).await {
                log::debug!("clipboard send to client {handle} failed: {e}");
            }
        }
    }

    /// Forwarded clipboard frame just landed via the listen side
    /// (the local clipboard has already been updated by
    /// `emulation::ListenTask`). Refresh the
    /// [`ClipboardMonitor`]'s last-known content so the next 500ms
    /// poll doesn't see this as a fresh local change and bounce it
    /// back, then forward to other peers honoring the recent-
    /// forwarded gate.
    async fn handle_clipboard_received(
        &mut self,
        from_addr: SocketAddr,
        from_fingerprint: String,
        content: String,
    ) {
        if let Some(monitor) = self.clipboard_monitor.as_ref() {
            monitor.update_last_content(content.clone());
        }
        let hash = clipboard_hash(&content);
        self.prune_recent_forwarded();
        let key = (from_fingerprint.clone(), hash);
        if self.recent_forwarded.contains_key(&key) {
            log::debug!(
                "skipping clipboard re-fan-out: already forwarded ({}, {} bytes) within {}ms",
                &from_fingerprint[..from_fingerprint.len().min(8)],
                content.len(),
                RECENT_FORWARD_TTL.as_millis()
            );
            return;
        }
        let targets = self.client_manager.clipboard_send_targets();
        let forward_targets: Vec<ClientHandle> = targets
            .into_iter()
            .filter(|h| {
                // Skip the client we just received from. Identified
                // by IP rather than full SocketAddr so a peer's
                // ephemeral source port (which differs between its
                // outgoing and our cached active_addr) doesn't
                // accidentally include them.
                self.client_manager
                    .active_addr(*h)
                    .map(|a| a.ip() != from_addr.ip())
                    .unwrap_or(true)
            })
            .collect();
        if forward_targets.is_empty() {
            return;
        }
        self.recent_forwarded.insert(key, Instant::now());
        log::info!(
            "forwarding clipboard ({} bytes, originator {}) to {} peer(s)",
            content.len(),
            &from_fingerprint[..from_fingerprint.len().min(8)],
            forward_targets.len()
        );
        for handle in forward_targets {
            let event = ProtoEvent::Clipboard {
                from_fingerprint: from_fingerprint.clone(),
                content: content.clone(),
            };
            if let Err(e) = self.conn.send(event, handle).await {
                log::debug!("clipboard forward to client {handle} failed: {e}");
            }
        }
    }

    fn prune_recent_forwarded(&mut self) {
        self.recent_forwarded
            .retain(|_, ts| ts.elapsed() < RECENT_FORWARD_TTL);
    }

    async fn handle_capture_event(&mut self, event: ICaptureEvent) {
        match event {
            ICaptureEvent::CaptureBegin { handle, handover } => {
                // we entered the capture zone for an incoming connection
                // => notify it that its capture should be released
                if let Some(incoming) = self.incoming_conn_info.get(&handle) {
                    self.emulation
                        .send_leave_event(incoming.addr, incoming.session, handover);
                }
            }
            ICaptureEvent::CaptureDisabled => {
                self.capture_status = Status::Disabled;
                self.notify_frontend(FrontendEvent::CaptureStatus(self.capture_status));
            }
            ICaptureEvent::CaptureEnabled => {
                self.capture_status = Status::Enabled;
                self.notify_frontend(FrontendEvent::CaptureStatus(self.capture_status));
            }
            ICaptureEvent::ClientEntered(handle) => {
                log::info!("entering client {handle} ...");
                self.spawn_hook_command(handle);
            }
            ICaptureEvent::PeerCommitUpdated(handle) => {
                self.broadcast_client(handle);
                if let Some(fp) = self.conn.peer_fingerprint(handle).await {
                    log::info!("client {handle}: identified peer fingerprint {fp}");
                    self.note_outgoing_peer_fingerprint(handle, fp);
                    if self.sync_client_positions_from_workspace() {
                        self.save_config().await;
                    }
                } else {
                    log::debug!(
                        "client {handle}: peer commit updated but no authenticated \
                         fingerprint available yet"
                    );
                }
            }
            ICaptureEvent::PeerCapabilities {
                handle,
                capabilities,
            } => {
                if let Some(fp) = self.conn.peer_fingerprint(handle).await {
                    self.note_outgoing_peer_fingerprint(handle, fp.clone());
                    self.note_peer_capabilities(&fp, capabilities);
                    if crate::workspace_state::WorkspaceState::peer_supports_shared(capabilities) {
                        self.push_local_topology_to_handle(handle).await;
                        if self.workspace.is_authority() {
                            self.publish_workspace_to_peers().await;
                        }
                    }
                }
            }
            ICaptureEvent::PeerTopology { handle, topology } => {
                let fp = match self.outgoing_peer_fps.get(&handle) {
                    Some(fp) => Some(fp.clone()),
                    None => self.conn.peer_fingerprint(handle).await,
                };
                if let Some(fp) = fp {
                    self.note_outgoing_peer_fingerprint(handle, fp.clone());
                    self.apply_peer_topology(fp, topology).await;
                }
            }
            ICaptureEvent::WorkspaceChunk {
                handle,
                revision,
                index,
                count,
                data,
            } => {
                let fp = match self.outgoing_peer_fps.get(&handle) {
                    Some(fp) => Some(fp.clone()),
                    None => self.conn.peer_fingerprint(handle).await,
                };
                if let Some(fp) = fp {
                    self.note_outgoing_peer_fingerprint(handle, fp.clone());
                    self.ingest_workspace_chunk(&fp, revision, index, count, data)
                        .await;
                }
            }
        }
    }

    async fn handle_resolver_event(&mut self, event: DnsEvent) {
        let handle = match event {
            DnsEvent::Resolving(handle) => {
                self.client_manager.set_resolving(handle, true);
                handle
            }
            DnsEvent::Resolved(handle, hostname, ips) => {
                self.client_manager.set_resolving(handle, false);
                match &ips {
                    Ok(ips) => log::info!("resolved {hostname} -> {ips:?}"),
                    Err(e) => log::warn!("could not resolve {hostname}: {e}"),
                }
                let ips = ips.unwrap_or_default();
                self.client_manager.set_dns_ips(handle, ips);
                self.eager_connect_if_pending(handle).await;
                handle
            }
        };
        self.broadcast_client(handle);
    }

    fn resolve(&self, handle: ClientHandle) {
        if let Some(hostname) = self.client_manager.get_hostname(handle) {
            self.resolver.resolve(handle, hostname);
        }
    }

    /// Kick an eager dial for an active client that has no transport
    /// yet. Called when new candidate addresses land (DNS or mDNS), so
    /// a Setup Layout `Connect` request issued before resolution
    /// completes still dials as soon as there is something to dial —
    /// without waiting for a screen-edge crossing. No-op for clients
    /// that are already connected, dialing, or inactive.
    async fn eager_connect_if_pending(&mut self, handle: ClientHandle) {
        let active = self
            .client_manager
            .get_state(handle)
            .is_some_and(|(_, s)| s.active);
        if !active || self.client_manager.active_addr(handle).is_some() {
            return;
        }
        if self.conn.connect_handle(handle).await {
            log::debug!("client {handle}: dial (re)started after candidate update");
        }
    }

    /// Apply a background latency sample and re-broadcast the client
    /// only when the stored value actually moved. The reading is
    /// quantized to 100 µs buckets so ordinary sub-microsecond jitter
    /// on a stable link doesn't churn the frontend every probe cycle.
    /// Also feeds the `Fastest`-mode convergence check.
    async fn handle_probe_result(&mut self, result: ProbeResult) {
        let ProbeResult {
            handle,
            ip,
            rtt_micros,
        } = result;
        let bucketed = rtt_micros.map(|us| us - (us % 100));
        if self.client_manager.set_latency(handle, ip, bucketed) {
            self.broadcast_client(handle);
        }
        self.maybe_upgrade_fastest(handle).await;
    }

    /// In `Fastest` mode (and only when not locked), nudge the live
    /// connection toward the lowest-latency candidate — but only once a
    /// candidate has been *sustainedly and substantially* faster than
    /// the active path (see [`ClientManager::fastest_upgrade_candidate`]
    /// and [`FASTEST_UPGRADE_STREAK`]), so probe noise can't cause
    /// flapping. Tearing down the connection makes the next send
    /// re-dial, which picks the new fastest.
    async fn maybe_upgrade_fastest(&mut self, handle: ClientHandle) {
        let eligible = self.client_manager.get_active_lock(handle).is_none()
            && self.client_manager.get_mode(handle) == ConnectionMode::Fastest;
        if !eligible {
            self.fastest_streak.remove(&handle);
            return;
        }
        if self
            .client_manager
            .fastest_upgrade_candidate(handle)
            .is_some()
        {
            let streak = self.fastest_streak.entry(handle).or_insert(0);
            *streak += 1;
            if *streak >= FASTEST_UPGRADE_STREAK {
                self.fastest_streak.remove(&handle);
                log::info!("client {handle}: switching to a sustainedly-faster interface");
                self.conn.reset_handle(handle).await;
            }
        } else {
            self.fastest_streak.remove(&handle);
        }
    }

    /// Fold a resolved peer advertisement into every client whose
    /// configured hostname matches the mDNS instance: add the
    /// discovered addresses to the candidate set and record per-address
    /// interface kinds. Re-broadcasts only the clients that changed.
    async fn handle_discovery_event(&mut self, event: DiscoveryEvent) {
        let DiscoveryEvent::Resolved {
            instance,
            addresses,
            interfaces,
        } = event;
        for handle in self.client_manager.registered_clients() {
            let matches = self
                .client_manager
                .get_hostname(handle)
                .is_some_and(|h| crate::discovery::normalize_mdns_name(&h) == instance);
            if !matches {
                continue;
            }
            // Discovered ips must land before interface labels so the
            // label filter (which keeps only current candidates) sees
            // the freshly-added addresses.
            let discovered_changed = self
                .client_manager
                .set_discovered_ips(handle, addresses.clone());
            let interfaces_changed = self
                .client_manager
                .set_interfaces(handle, interfaces.clone());
            if discovered_changed {
                // The candidate set moved, so any in-progress
                // Fastest-upgrade streak no longer describes the
                // current candidates — start it fresh.
                self.fastest_streak.remove(&handle);
            }
            if discovered_changed || interfaces_changed {
                self.broadcast_client(handle);
                self.eager_connect_if_pending(handle).await;
            }
        }
    }

    /// Periodic discovery housekeeping: re-publish our advertisement
    /// (primary interface may have changed) and re-evaluate which
    /// network we're on for per-network lock resolution.
    async fn on_discovery_refresh(&mut self) {
        self.discovery.refresh();
        self.refresh_network().await;
    }

    /// Recompute the current-network fingerprint. On change, re-resolve
    /// every client's active lock and re-dial those whose lock moved so
    /// the new network's pin (or its absence) takes effect at once.
    async fn refresh_network(&mut self) {
        let net = current_network_id();
        if net == self.current_network {
            return;
        }
        log::info!("network changed: {:?} -> {:?}", self.current_network, net);
        self.current_network = net;
        for handle in self.client_manager.registered_clients() {
            if self
                .client_manager
                .recompute_active_lock(handle, self.current_network.as_deref())
            {
                self.conn.reset_handle(handle).await;
                self.broadcast_client(handle);
            }
        }
    }

    fn sync_frontend(&mut self) {
        self.enumerate();
        self.notify_frontend(FrontendEvent::EmulationStatus(self.emulation_status));
        self.notify_frontend(FrontendEvent::CaptureStatus(self.capture_status));
        self.notify_frontend(FrontendEvent::PortChanged(self.port, None));
        self.notify_frontend(FrontendEvent::PublicKeyFingerprint(
            self.public_key_fingerprint.clone(),
        ));
        self.notify_frontend(FrontendEvent::ReleaseThreshold(
            self.config.release_threshold_px(),
        ));
        self.notify_frontend(FrontendEvent::ReleaseBind(self.config.release_bind()));
        self.notify_frontend(FrontendEvent::MdnsDiscovery(self.config.mdns_discovery()));
        let keys = self.authorized_keys.read().expect("lock").clone();
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(keys));
        let host_list = self.config.clipboard_suppression().host().clone();
        self.notify_frontend(FrontendEvent::SuppressedAppsUpdated(host_list));
        let recovery_events: Vec<_> = self
            .remote_host_states
            .iter()
            .map(|(fingerprint, recovery)| FrontendEvent::RemoteHostState {
                fingerprint: fingerprint.clone(),
                addr: recovery.addr,
                state: recovery.state,
            })
            .collect();
        for event in recovery_events {
            self.notify_frontend(event);
        }
        self.notify_frontend(FrontendEvent::WorkspaceUpdated(self.workspace_ipc()));
    }

    const ENTER_HANDLE_BEGIN: u64 = u64::MAX / 2 + 1;

    fn add_incoming(
        &mut self,
        addr: SocketAddr,
        session: ListenerSession,
        pos: Position,
        fingerprint: String,
    ) {
        let handle = Self::ENTER_HANDLE_BEGIN + self.next_trigger_handle;
        self.next_trigger_handle += 1;
        self.capture.create(
            handle,
            pos,
            CaptureType::EnterOnly,
            mousehop_ipc::ClientKeyMap::default(),
            None,
        );
        self.incoming_conns.insert(addr);
        self.incoming_conn_info.insert(
            handle,
            Incoming {
                fingerprint,
                addr,
                session,
                pos,
            },
        );
    }

    fn update_incoming(
        &mut self,
        addr: SocketAddr,
        session: ListenerSession,
        pos: Position,
        fingerprint: String,
    ) {
        let incoming = self
            .incoming_conn_info
            .values()
            .find(|incoming| incoming.addr == addr)
            .expect("no such client");
        let previous_session = incoming.session;
        let changed = incoming.session != session
            || incoming.fingerprint != fingerprint
            || incoming.pos != pos;
        if changed {
            self.remove_incoming(addr, previous_session);
            self.add_incoming(addr, session, pos, fingerprint.clone());
            self.notify_frontend(FrontendEvent::IncomingDisconnected(addr));
            self.notify_frontend(FrontendEvent::DeviceEntered {
                fingerprint,
                addr,
                pos,
            });
        }
    }

    fn incoming_session(&self, addr: SocketAddr) -> Option<ListenerSession> {
        self.incoming_conn_info
            .values()
            .find(|incoming| incoming.addr == addr)
            .map(|incoming| incoming.session)
    }

    fn remove_incoming(
        &mut self,
        addr: SocketAddr,
        session: ListenerSession,
    ) -> Option<SocketAddr> {
        let handle = self
            .incoming_conn_info
            .iter()
            .find(|(_, incoming)| incoming.addr == addr && incoming.session == session)
            .map(|(k, _)| *k)?;
        self.capture.destroy(handle);
        self.incoming_conns.remove(&addr);
        self.incoming_conn_info
            .remove(&handle)
            .map(|incoming| incoming.addr)
    }

    fn mark_remote_host_unavailable(&mut self, addr: SocketAddr) {
        let update = mark_locked_remote_host_unavailable(&mut self.remote_host_states, addr);
        if let Some((fingerprint, addr)) = update {
            self.notify_frontend(FrontendEvent::RemoteHostState {
                fingerprint,
                addr,
                state: RemoteHostState::Unavailable,
            });
        }
    }

    fn notify_frontend(&mut self, event: FrontendEvent) {
        self.pending_frontend_events.push_back(event);
        self.frontend_event_pending.notify_one();
    }

    fn add_authorized_key(&mut self, desc: String, fp: String) {
        // New authorizations land with default post-processing; the
        // user can tune natural-scroll / sensitivity from the
        // expanded row in the Incoming Connections list.
        let entry = IncomingPeerConfig {
            description: desc,
            ..IncomingPeerConfig::default()
        };
        self.authorized_keys
            .write()
            .expect("lock")
            .insert(fp, entry);
        let keys = self.authorized_keys.read().expect("lock").clone();
        self.emulation.set_incoming_peers(keys.clone());
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(keys));
    }

    fn remove_authorized_key(&mut self, fp: String) {
        self.authorized_keys.write().expect("lock").remove(&fp);
        let keys = self.authorized_keys.read().expect("lock").clone();
        self.emulation.set_incoming_peers(keys.clone());
        self.notify_frontend(FrontendEvent::AuthorizedUpdated(keys));
    }

    fn enumerate(&mut self) {
        let clients = self.client_manager.get_client_states();
        self.notify_frontend(FrontendEvent::Enumerate(clients));
    }

    fn add_client(&mut self) {
        let handle = self.client_manager.add_client();
        log::info!("added client {handle}");
        let (c, s) = self.client_manager.get_state(handle).unwrap();
        self.notify_frontend(FrontendEvent::Created(handle, c, s));
    }

    fn set_client_active(&mut self, handle: ClientHandle, active: bool) {
        if active {
            self.activate_client(handle);
        } else {
            self.deactivate_client(handle);
        }
    }

    fn deactivate_client(&mut self, handle: ClientHandle) {
        log::debug!("deactivating client {handle}");
        if self.client_manager.deactivate_client(handle) {
            self.capture.destroy(handle);
            self.broadcast_client(handle);
            log::info!("deactivated client {handle}");
        }
    }

    fn activate_client(&mut self, handle: ClientHandle) {
        log::debug!("activating client {handle}");

        /* resolve dns on activate */
        self.resolve(handle);

        /* deactivate potential other client at this position */
        let Some(pos) = self.client_manager.get_pos(handle) else {
            log::warn!("cannot activate client {handle}: no position configured");
            return;
        };

        if let Some(other) = self.client_manager.client_at(pos) {
            if other != handle {
                self.deactivate_client(other);
            }
        }

        /* activate the client */
        if self.client_manager.activate_client(handle) {
            /* notify capture and frontends */
            let key_map = self.client_manager.key_map(handle);
            let crossing_modifier = self.client_manager.required_crossing_modifier(handle);
            self.capture.create(
                handle,
                pos,
                CaptureType::Default,
                key_map,
                crossing_modifier,
            );
            self.broadcast_client(handle);
            log::info!("activated client {handle} ({pos})");
        } else {
            log::debug!("client {handle} already active; activation is a no-op");
        }
    }

    fn change_port(&mut self, port: u16) {
        if self.port != port {
            self.emulation.request_port_change(port);
        } else {
            self.notify_frontend(FrontendEvent::PortChanged(self.port, None));
        }
    }

    async fn remove_client(&mut self, handle: ClientHandle) {
        // Retire the exact outbound DTLS generation before Slab can reuse this
        // numeric handle for a different configured peer. The remote side
        // releases its emulation handle on connection close, and Capture gets
        // the matching terminal event before any replacement can dial.
        self.conn.reset_handle(handle).await;
        if self
            .client_manager
            .remove_client(handle)
            .map(|(_, s)| s.active)
            .unwrap_or(false)
        {
            self.capture.destroy(handle);
        }
        self.notify_frontend(FrontendEvent::Deleted(handle));
        self.outgoing_peer_fps.remove(&handle);
        self.push_clipboard_sync_allow();
    }

    fn update_fix_ips(&mut self, handle: ClientHandle, fix_ips: Vec<IpAddr>) {
        self.client_manager.set_fix_ips(handle, fix_ips);
        self.broadcast_client(handle);
    }

    fn update_hostname(&mut self, handle: ClientHandle, hostname: Option<String>) {
        log::info!("hostname changed: {hostname:?}");
        if self.client_manager.set_hostname(handle, hostname.clone()) {
            self.resolve(handle);
        }
        self.broadcast_client(handle);
    }

    fn update_port(&mut self, handle: ClientHandle, port: u16) {
        self.client_manager.set_port(handle, port);
        self.broadcast_client(handle);
    }

    fn update_pos(&mut self, handle: ClientHandle, pos: Position) {
        // update state in event input emulator & input capture
        if self.client_manager.set_pos(handle, pos) {
            self.deactivate_client(handle);
            self.activate_client(handle);
        }
        self.broadcast_client(handle);
    }

    fn update_enter_hook(&mut self, handle: ClientHandle, enter_hook: Option<String>) {
        self.client_manager.set_enter_hook(handle, enter_hook);
        self.broadcast_client(handle);
    }

    fn broadcast_client(&mut self, handle: ClientHandle) {
        let event = self
            .client_manager
            .get_state(handle)
            .map(|(c, s)| FrontendEvent::State(handle, c, s))
            .unwrap_or(FrontendEvent::NoSuchClient(handle));
        self.notify_frontend(event);
        // IPs / active_addr may have changed — keep the receive-side
        // clipboard allow list in sync without a separate call site
        // for every DNS/discovery update path.
        self.push_clipboard_sync_allow();
    }

    fn spawn_hook_command(&self, handle: ClientHandle) {
        let Some(cmd) = self.client_manager.get_enter_cmd(handle) else {
            return;
        };
        tokio::task::spawn_local(async move {
            log::info!("spawning command!");
            let mut child = match Command::new("sh").arg("-c").arg(cmd.as_str()).spawn() {
                Ok(c) => c,
                Err(e) => {
                    log::warn!("could not execute cmd: {e}");
                    return;
                }
            };
            match child.wait().await {
                Ok(s) => {
                    if s.success() {
                        log::info!("{cmd} exited successfully");
                    } else {
                        log::warn!("{cmd} exited with {s}");
                    }
                }
                Err(e) => log::warn!("{cmd}: {e}"),
            }
        });
    }
}

/// Topologies used when applying a workspace draft: prefer live peer
/// topologies, fall back to `ipc.devices` so the daemon validates the
/// same geometry the GTK editor showed (including peers whose
/// IdentifiedTopology has not landed yet).
fn topologies_for_apply(
    live: &std::collections::BTreeMap<String, input_event::workspace::LocalTopology>,
    ipc: &mousehop_ipc::WorkspaceIpc,
) -> std::collections::BTreeMap<String, input_event::workspace::LocalTopology> {
    let mut map = std::collections::BTreeMap::new();
    for placement in &ipc.placements {
        if let Some(topo) = live.get(&placement.fingerprint) {
            map.insert(placement.fingerprint.clone(), topo.clone());
            continue;
        }
        if let Some(device) = ipc
            .devices
            .iter()
            .find(|d| d.fingerprint == placement.fingerprint)
        {
            if let Some(topo) = topology_from_device_ipc(device) {
                map.insert(placement.fingerprint.clone(), topo);
            }
        }
    }
    // Keep any live topologies for peers not in this draft (harmless for
    // derive_routes which only walks placements).
    for (fp, topo) in live {
        map.entry(fp.clone()).or_insert_with(|| topo.clone());
    }
    map
}

fn topology_from_device_ipc(
    device: &mousehop_ipc::WorkspaceDeviceIpc,
) -> Option<input_event::workspace::LocalTopology> {
    use input_event::display::DisplayRect;
    use input_event::workspace::{DisplayId, LocalDisplay, LocalTopology};
    const PLACEHOLDER_W: u32 = 1920;
    const PLACEHOLDER_H: u32 = 1080;
    let displays = if device.displays.is_empty() {
        vec![LocalDisplay {
            id: DisplayId::new("placeholder").expect("placeholder id"),
            rect: DisplayRect::new(0, 0, PLACEHOLDER_W, PLACEHOLDER_H).expect("placeholder rect"),
            scale: None,
            rotation: None,
        }]
    } else {
        device
            .displays
            .iter()
            .filter_map(|d| {
                Some(LocalDisplay {
                    id: DisplayId::new(d.id.clone())?,
                    rect: DisplayRect::new(d.x, d.y, d.width, d.height)?,
                    scale: None,
                    rotation: None,
                })
            })
            .collect()
    };
    LocalTopology::try_new(displays, 1, 1).ok()
}

/// `tokio::select!` arm helper for the optional [`ClipboardMonitor`].
/// Resolves to `Some(event)` when the monitor surfaces a change and
/// to a never-completing future when no monitor is alive — keeping
/// the surrounding `select!` from busy-spinning when clipboard sync
/// is unavailable on the host.
async fn recv_clipboard(
    monitor: &mut Option<ClipboardMonitor>,
) -> Option<input_capture::CaptureEvent> {
    match monitor.as_mut() {
        Some(m) => m.recv().await,
        None => std::future::pending().await,
    }
}

/// `tokio::select!` arm helper for the discovery event stream. Pends
/// forever once the channel is closed so the `select!` doesn't
/// busy-spin during shutdown.
async fn recv_discovery(rx: &mut Receiver<DiscoveryEvent>) -> DiscoveryEvent {
    match rx.recv().await {
        Some(event) => event,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_hash_is_deterministic_within_run() {
        let h1 = clipboard_hash("hello, world");
        let h2 = clipboard_hash("hello, world");
        assert_eq!(h1, h2);
    }

    #[test]
    fn clipboard_hash_distinguishes_different_inputs() {
        assert_ne!(clipboard_hash("foo"), clipboard_hash("bar"));
        assert_ne!(clipboard_hash(""), clipboard_hash("\0"));
    }

    #[test]
    fn recent_forwarded_prune_evicts_expired_entries() {
        // Mirrors `Service::prune_recent_forwarded` so the eviction
        // contract is documented as code rather than implicit in
        // `HashMap::retain`.
        let mut map: HashMap<(String, u64), Instant> = HashMap::new();
        let now = Instant::now();
        let stale = now
            .checked_sub(Duration::from_secs(2))
            .expect("clock far enough from epoch for the test to subtract 2s");
        map.insert(("fp_a".into(), 1), stale);
        map.insert(("fp_b".into(), 2), now);
        map.retain(|_, ts| ts.elapsed() < RECENT_FORWARD_TTL);
        assert!(!map.contains_key(&("fp_a".to_string(), 1)));
        assert!(map.contains_key(&("fp_b".to_string(), 2)));
    }

    #[test]
    fn disconnect_downgrades_confirmed_lock_to_unavailable() {
        let addr: SocketAddr = "192.0.2.4:4252".parse().expect("address");
        let mut states = HashMap::from([(
            "peer-fingerprint".to_owned(),
            RemoteHostRecovery {
                addr,
                state: RemoteHostState::Locked,
            },
        )]);

        assert_eq!(
            mark_locked_remote_host_unavailable(&mut states, addr),
            Some(("peer-fingerprint".to_owned(), addr))
        );
        assert_eq!(
            states["peer-fingerprint"].state,
            RemoteHostState::Unavailable
        );
        assert_eq!(
            mark_locked_remote_host_unavailable(&mut states, addr),
            None,
            "an unavailable peer must not be reported as a fresh lock"
        );
    }

    #[test]
    fn repeated_wire_state_does_not_reopen_recovery_ui() {
        let addr: SocketAddr = "192.0.2.4:4252".parse().expect("address");
        let mut states = HashMap::new();
        assert!(record_remote_host_state(
            &mut states,
            "peer-fingerprint",
            addr,
            RemoteHostState::Locked,
        ));
        assert!(!record_remote_host_state(
            &mut states,
            "peer-fingerprint",
            addr,
            RemoteHostState::Locked,
        ));
        assert!(record_remote_host_state(
            &mut states,
            "peer-fingerprint",
            addr,
            RemoteHostState::Unlocked,
        ));
        assert!(!record_remote_host_state(
            &mut states,
            "peer-fingerprint",
            addr,
            RemoteHostState::Unlocked,
        ));
    }

    #[test]
    fn topologies_for_apply_prefers_live_then_ipc_devices() {
        use input_event::display::DisplayRect;
        use input_event::workspace::{DisplayId, LocalDisplay, LocalTopology};
        use mousehop_ipc::{
            WorkspaceDeviceIpc, WorkspaceDisplayIpc, WorkspaceIpc, WorkspacePlacementIpc,
        };

        let live_topo = LocalTopology::try_new(
            vec![LocalDisplay {
                id: DisplayId::new("live").unwrap(),
                rect: DisplayRect::new(0, 0, 1600, 900).unwrap(),
                scale: None,
                rotation: None,
            }],
            2,
            3,
        )
        .unwrap();
        let mut live = std::collections::BTreeMap::new();
        live.insert("peer-live".into(), live_topo.clone());

        let ipc = WorkspaceIpc {
            placements: vec![
                WorkspacePlacementIpc {
                    fingerprint: "peer-live".into(),
                    origin_x: 0,
                    origin_y: 0,
                },
                WorkspacePlacementIpc {
                    fingerprint: "peer-ipc".into(),
                    origin_x: 1600,
                    origin_y: 0,
                },
            ],
            devices: vec![
                WorkspaceDeviceIpc {
                    fingerprint: "peer-live".into(),
                    label: "Live".into(),
                    presence: "online".into(),
                    displays: vec![WorkspaceDisplayIpc {
                        id: "stale".into(),
                        x: 0,
                        y: 0,
                        width: 800,
                        height: 600,
                    }],
                },
                WorkspaceDeviceIpc {
                    fingerprint: "peer-ipc".into(),
                    label: "Ipc".into(),
                    presence: "online".into(),
                    displays: vec![WorkspaceDisplayIpc {
                        id: "ipc-d0".into(),
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    }],
                },
            ],
            ..Default::default()
        };

        let map = topologies_for_apply(&live, &ipc);
        assert_eq!(map.get("peer-live"), Some(&live_topo));
        let ipc_topo = map.get("peer-ipc").expect("ipc fallback");
        assert_eq!(ipc_topo.displays[0].id.as_str(), "ipc-d0");
        assert_eq!(ipc_topo.displays[0].rect.size(), (1920, 1080));
    }
}
