use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinHandle};
use tokio::net::tcp::OwnedReadHalf;

use rustmud::color::colorize;
use rustmud::proto::{GameMsg, GatewayMsg};
use rustmud::telnet::{gmcp_frame, gmcp_route, GmcpIn, GmcpRoute, GmcpSupport, LineDecoder, DO_NAWS, WILL_GMCP};

const TCP_ADDR:    &str = "0.0.0.0:4000";
use rustmud::instance::SOCKET_PATH;

/// Messages queued per client. A client that lets this many pile up is not
/// reading its socket; it is dropped rather than allowed to stall everyone.
const CLIENT_QUEUE: usize = 256;
/// A single write that takes longer than this means the client has stopped reading.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Input lines one client may have waiting for the game. Past this, that
/// client's new input is dropped, so a flooder only ever throttles itself.
const MAX_PENDING_INPUT_PER_CLIENT: usize = 64;
/// Backstop across all clients, bounding memory if many connections flood at once.
const MAX_PENDING_INPUT: usize = 4096;
/// Simultaneous connections allowed from one address. Players behind a shared
/// address (a household, an office) count together. Loopback is exempt so a
/// proxy or web client on this host does not put every player under one cap.
const MAX_CONNECTIONS_PER_IP: usize = 8;

type ClientId = u32;
type TcpWriter  = tokio::net::tcp::OwnedWriteHalf;
type UnixWriter = tokio::net::unix::OwnedWriteHalf;

// Per-connection state the gateway retains across game reboots.
struct ClientInfo {
    out:          mpsc::Sender<Vec<u8>>,
    pending:      Arc<AtomicUsize>,
    busy:         BusyNotice,
    writer_task:  JoinHandle<()>,
    reader:       AbortHandle,
    addr:         SocketAddr,
    character_id: Option<String>,  // set once the game authenticates the client
    window:       Option<(u16, u16)>,
    /// False when the latest window size could not be queued (input caps); it is
    /// sent with the client's next input instead.
    window_sent:  bool,
    /// True when a GmcpReady could not be queued (input caps); it is sent with
    /// the client's next input instead.
    gmcp_owed:    bool,
    hello_logged: bool,
    // TODO: auto-detect via TTYPE/MTTS telnet negotiation; allow player override with `color on/off`
    color:        bool,
    /// Kept here, not in the game, so it survives game reboots like the connection does.
    gmcp:         GmcpSupport,
}

impl ClientInfo {
    /// Queues text without waiting. Returns false if the client's queue is full
    /// or its writer has died.
    fn deliver(&self, text: &str) -> bool {
        self.deliver_bytes(colorize(text, self.color).into_bytes())
    }

    fn deliver_bytes(&self, bytes: Vec<u8>) -> bool {
        self.out.try_send(bytes).is_ok()
    }

    /// Tells a GMCP client why the connection is about to close.
    fn goodbye(&self, reason: &str) {
        if self.gmcp.allows("Core.Goodbye") {
            let data = serde_json::to_string(reason).unwrap_or_default();
            self.deliver_bytes(gmcp_frame("Core.Goodbye", &data));
        }
    }

    /// Stops reading from the client. Queued output is still flushed by the
    /// writer task, which then closes the socket once `out` is dropped.
    fn close(self) -> JoinHandle<()> {
        self.reader.abort();
        self.writer_task
    }

    /// Closes the connection immediately, discarding anything still queued.
    fn kill(self) {
        self.reader.abort();
        self.writer_task.abort();
    }
}

/// The game connection. Writes go through a dedicated task so the central loop
/// never blocks on the game: if it did, a burst of input could deadlock the
/// gateway and the game, each waiting for the other to read.
struct GameLink {
    tx:            mpsc::UnboundedSender<GameLine>,
    pending_input: Arc<AtomicUsize>,
}

/// A line for the game; input lines carry the sending client's backlog counter.
type GameLine = (String, Option<Arc<AtomicUsize>>);

#[derive(Debug, PartialEq, Eq)]
enum InputRefused {
    /// This client (or, as a backstop, everyone) has too much input queued.
    Busy,
    /// The game writer has stopped; the link is about to be replaced.
    Closed,
}

impl GameLink {
    fn connect(writer: UnixWriter) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let pending_input = Arc::new(AtomicUsize::new(0));
        tokio::spawn(game_writer(writer, rx, Arc::clone(&pending_input)));
        GameLink { tx, pending_input }
    }

    /// Connect/disconnect messages are always queued: dropping one would
    /// leave the game's session state wrong.
    fn send_control(&self, msg: GameMsg) {
        let _ = self.tx.send((to_line(&msg), None));
    }

    fn send_input(&self, client_id: ClientId, line: String, client_pending: &Arc<AtomicUsize>)
        -> Result<(), InputRefused>
    {
        self.send_capped(GameMsg::Input { client_id, line }, client_pending)
    }

    /// Client-driven messages count against the input caps, so a client cannot
    /// grow the game queue without bound.
    fn send_capped(&self, msg: GameMsg, client_pending: &Arc<AtomicUsize>) -> Result<(), InputRefused> {
        if self.tx.is_closed() {
            return Err(InputRefused::Closed);
        }
        if client_pending.load(Ordering::Relaxed) >= MAX_PENDING_INPUT_PER_CLIENT
            || self.pending_input.load(Ordering::Relaxed) >= MAX_PENDING_INPUT
        {
            return Err(InputRefused::Busy);
        }
        let text = to_line(&msg);
        client_pending.fetch_add(1, Ordering::Relaxed);
        self.pending_input.fetch_add(1, Ordering::Relaxed);
        if self.tx.send((text, Some(Arc::clone(client_pending)))).is_err() {
            client_pending.fetch_sub(1, Ordering::Relaxed);
            self.pending_input.fetch_sub(1, Ordering::Relaxed);
            return Err(InputRefused::Closed);
        }
        Ok(())
    }
}

fn to_line(msg: &GameMsg) -> String {
    let mut line = serde_json::to_string(msg).unwrap();
    line.push('\n');
    line
}

async fn game_writer(
    mut writer: UnixWriter,
    mut rx: mpsc::UnboundedReceiver<GameLine>,
    pending_input: Arc<AtomicUsize>,
) {
    while let Some((line, client_pending)) = rx.recv().await {
        release_slot(client_pending, &pending_input);
        if writer.write_all(line.as_bytes()).await.is_err() {
            break;
        }
    }
    // Client counters outlive this link. Lines that will never be sent must
    // give their slots back, or the client stays "busy" after the game returns.
    rx.close();
    while let Ok((_, client_pending)) = rx.try_recv() {
        release_slot(client_pending, &pending_input);
    }
}

fn release_slot(client_pending: Option<Arc<AtomicUsize>>, pending_input: &AtomicUsize) {
    if let Some(c) = client_pending {
        c.fetch_sub(1, Ordering::Relaxed);
        pending_input.fetch_sub(1, Ordering::Relaxed);
    }
}

/// One "server busy" notice per burst of refused input. A notice per refused
/// line would itself flood the client's output queue and get them dropped.
#[derive(Debug, Default)]
struct BusyNotice {
    sent: bool,
}

impl BusyNotice {
    /// Records whether the latest input was refused; true if a notice should go out now.
    fn on_input(&mut self, refused: bool) -> bool {
        let notify = refused && !self.sent;
        self.sent = refused;
        notify
    }
}

// All events funnel to the central handler task via this channel.
enum Event {
    ClientConnected(ClientId, SocketAddr, OwnedReadHalf, TcpWriter),
    ClientInput(ClientId, String),
    ClientWindow(ClientId, u16, u16),
    ClientGmcp(ClientId, Vec<GmcpIn>),
    ClientDropped(ClientId),
    GameConnected(UnixWriter),
    GameMsg(GatewayMsg),
    GameDropped,
}

#[tokio::main]
async fn main() {
    let run_dir = std::path::Path::new(rustmud::instance::RUN_DIR);
    // Held for the life of the process. Only with it is the socket left over
    // from an earlier gateway, never a live one's, and safe to remove.
    let _lock = rustmud::instance::prepare_run_dir(run_dir)
        .and_then(|()| rustmud::instance::lock(run_dir, "gateway"))
        .unwrap_or_else(|e| { eprintln!("Cannot start the gateway: {e}"); std::process::exit(1) });
    let _ = std::fs::remove_file(SOCKET_PATH);

    let (tx, mut rx) = mpsc::channel::<Event>(512);
    let next_id = Arc::new(AtomicU32::new(1));

    let reader_tx = tx.clone();
    let tx2 = tx.clone();
    let id_counter = Arc::clone(&next_id);
    tokio::spawn(async move { tcp_accept_loop(tx2, id_counter).await });

    let tx3 = tx.clone();
    tokio::spawn(async move { unix_accept_loop(tx3).await });

    eprintln!("Gateway listening on {TCP_ADDR}");
    eprintln!("Waiting for game on {SOCKET_PATH}");

    // Central state — only this task touches it, so no locking needed.
    let mut clients: HashMap<ClientId, ClientInfo> = HashMap::new();
    let mut game: Option<GameLink> = None;

    while let Some(event) = rx.recv().await {
        match event {
            Event::ClientConnected(id, addr, read_half, mut writer) => {
                let from_ip = clients.values().map(|c| c.addr.ip());
                if over_ip_limit(from_ip, addr.ip()) {
                    eprintln!("Refused connection from {addr}: {MAX_CONNECTIONS_PER_IP} already open from that address");
                    tokio::spawn(async move {
                        let msg = "Too many connections from your address. Close one and try again.\r\n";
                        let _ = tokio::time::timeout(WRITE_TIMEOUT, writer.write_all(msg.as_bytes())).await;
                        let _ = writer.shutdown().await;
                        drop(read_half);
                    });
                    continue;
                }
                eprintln!("Client {id} connected from {addr}");
                // A fresh socket's send buffer is empty, so this tiny write cannot block.
                let _ = writer.try_write(&[DO_NAWS, WILL_GMCP].concat());
                let (out, out_rx) = mpsc::channel(CLIENT_QUEUE);
                let writer_task = tokio::spawn(client_writer(id, writer, out_rx, reader_tx.clone()));
                // The reader is started here, by this loop, rather than in the accept
                // loop: its events queue behind this one, so its first input or an
                // immediate hang-up can never be handled before the client is registered.
                let reader = tokio::spawn(client_reader(id, read_half, reader_tx.clone())).abort_handle();
                clients.insert(id, ClientInfo {
                    out, pending: Arc::new(AtomicUsize::new(0)), busy: BusyNotice::default(),
                    writer_task, reader, addr, character_id: None, window: None, window_sent: true, color: true,
                    gmcp: GmcpSupport::default(), gmcp_owed: false, hello_logged: false,
                });
                match &game {
                    Some(gw) => gw.send_control(GameMsg::Connect {
                        client_id: id, addr: addr.to_string(), character_id: None,
                    }),
                    None => write_client(&mut clients, &game, id,
                        "[Game is starting up. Please wait...]\n\n"),
                }
            }

            Event::ClientInput(id, line) => {
                let Some(info) = clients.get_mut(&id) else { continue };
                if let (false, Some((width, height)), Some(gw)) = (info.window_sent, info.window, &game) {
                    info.window_sent = gw.send_capped(GameMsg::WindowSize { client_id: id, width, height }, &info.pending).is_ok();
                }
                if let (true, Some(gw)) = (info.gmcp_owed, &game) {
                    info.gmcp_owed = gw.send_capped(GameMsg::GmcpReady { client_id: id }, &info.pending).is_err();
                }
                let refused = match &game {
                    Some(gw) => gw.send_input(id, line, &info.pending).err(),
                    None     => Some(InputRefused::Closed),
                };
                let notify_busy = info.busy.on_input(refused == Some(InputRefused::Busy));
                match refused {
                    None => {}
                    Some(InputRefused::Busy) => if notify_busy {
                        write_client(&mut clients, &game, id, "[Server busy: input dropped.]\n");
                    },
                    Some(InputRefused::Closed) => write_client(&mut clients, &game, id,
                        &rustmud::color::colorize("{*}{R}[Game is rebooting. Please wait...]{/}\n", true)),
                }
            }

            Event::ClientWindow(id, width, height) => {
                let Some(info) = clients.get_mut(&id) else { continue };
                if info.window == Some((width, height)) {
                    continue;
                }
                info.window = Some((width, height));
                info.window_sent = match &game {
                    Some(gw) => gw.send_capped(GameMsg::WindowSize { client_id: id, width, height }, &info.pending).is_ok(),
                    None     => true,
                };
            }

            Event::ClientGmcp(id, events) => {
                let Some(info) = clients.get_mut(&id) else { continue };
                let mut gained = false;
                let mut replies = Vec::new();
                for event in &events {
                    gained |= info.gmcp.apply(event);
                    let GmcpIn::Message { name, data } = event else { continue };
                    match gmcp_route(name) {
                        GmcpRoute::Gateway => {}
                        GmcpRoute::Hello   => if !info.hello_logged {
                            info.hello_logged = true;
                            let short: String = data.chars().take(120).collect();
                            eprintln!("Client {id} GMCP hello: {short:?}");
                        },
                        GmcpRoute::Ping    => if info.gmcp.enabled { replies.push(gmcp_frame("Core.Ping", "")) },
                        GmcpRoute::Game    => if let Some(gw) = &game {
                            let msg = GameMsg::Gmcp { client_id: id, message: name.clone(), data: data.clone() };
                            // A refused request just goes unanswered; the client can ask again.
                            let _ = gw.send_capped(msg, &info.pending);
                        },
                    }
                }
                for frame in replies {
                    send_client(&mut clients, &game, id, frame);
                }
                let Some(info) = clients.get_mut(&id) else { continue };
                // A lost GmcpReady would leave the client without its name, status
                // and lists, so a refused one is owed and retried with the next input.
                if let (true, Some(gw)) = (gained, &game) {
                    info.gmcp_owed = gw.send_capped(GameMsg::GmcpReady { client_id: id }, &info.pending).is_err();
                }
            }

            Event::ClientDropped(id) => {
                if let Some(info) = clients.remove(&id) {
                    eprintln!("Client {id} dropped");
                    info.kill();
                    if let Some(gw) = &game {
                        gw.send_control(GameMsg::Disconnect { client_id: id });
                    }
                }
            }

            Event::GameConnected(writer) => {
                eprintln!("Game connected.");
                game = Some(GameLink::connect(writer));
                // Re-announce every connected client, including their character_id if known.
                // The game uses character_id to restore state without prompting the player.
                let ids: Vec<ClientId> = clients.keys().copied().collect();
                for id in ids {
                    let character_id = clients[&id].character_id.clone();
                    if let Some(gw) = &game {
                        gw.send_control(GameMsg::Connect {
                            client_id: id,
                            addr: clients[&id].addr.to_string(),
                            character_id,
                        });
                        if let Some((width, height)) = clients[&id].window {
                            gw.send_control(GameMsg::WindowSize { client_id: id, width, height });
                        }
                        // A new game process knows nothing of this client's GMCP.
                        if clients[&id].gmcp.is_active() {
                            gw.send_control(GameMsg::GmcpReady { client_id: id });
                        }
                        if let Some(info) = clients.get_mut(&id) {
                            info.window_sent = true;
                            info.gmcp_owed = false;
                        }
                    }
                }
            }

            Event::GameMsg(msg) => match msg {
                GatewayMsg::Output { client_id, text } => {
                    write_client(&mut clients, &game, client_id, &text);
                }
                GatewayMsg::Gmcp { client_id, message, data } => {
                    let allowed = clients.get(&client_id).is_some_and(|c| c.gmcp.allows(&message));
                    if allowed {
                        send_client(&mut clients, &game, client_id, gmcp_frame(&message, &data));
                    }
                }
                GatewayMsg::Broadcast { text } => {
                    let ids: Vec<ClientId> = clients.keys().copied().collect();
                    for id in ids {
                        write_client(&mut clients, &game, id, &text);
                    }
                }
                GatewayMsg::Disconnect { client_id } => {
                    if let Some(info) = clients.remove(&client_id) {
                        info.goodbye("Goodbye.");
                        drop(info.close());
                        eprintln!("Client {client_id} disconnected by game.");
                    }
                }
                GatewayMsg::Authenticated { client_id, character_id } => {
                    if let Some(info) = clients.get_mut(&client_id) {
                        eprintln!("Client {client_id} authenticated as '{character_id}'");
                        info.character_id = Some(character_id);
                    }
                }
                GatewayMsg::DisconnectAll { message } => {
                    eprintln!("Disconnecting all clients: {message}");
                    for (_, info) in clients.drain() {
                        info.deliver(&format!("\n{message}\n"));
                        info.goodbye(&message);
                        drop(info.close());
                    }
                }
                GatewayMsg::Shutdown => {
                    eprintln!("Shutdown requested by game. Goodbye.");
                    let mut writers = Vec::new();
                    for (_, info) in clients.drain() {
                        info.deliver("\nThe game is shutting down. Goodbye!\n");
                        info.goodbye("The game is shutting down.");
                        writers.push(info.close());
                    }
                    // Give queued goodbyes a moment to reach clients before exiting.
                    let _ = tokio::time::timeout(Duration::from_secs(2), async {
                        for w in writers { let _ = w.await; }
                    }).await;
                    std::process::exit(0);
                }
            },

            Event::GameDropped => {
                eprintln!("Game disconnected.");
                game = None;
                let ids: Vec<ClientId> = clients.keys().copied().collect();
                for id in ids {
                    write_client(&mut clients, &game, id,
                        &rustmud::color::colorize("\n{*}{R}[Game is rebooting. Please wait...]{/}\n", true));
                }
            }
        }
    }
}

fn over_ip_limit(open_from: impl Iterator<Item = IpAddr>, ip: IpAddr) -> bool {
    !ip.is_loopback() && open_from.filter(|&o| o == ip).count() >= MAX_CONNECTIONS_PER_IP
}

// --- TCP accept loop ---

async fn tcp_accept_loop(tx: mpsc::Sender<Event>, next_id: Arc<AtomicU32>) {
    let listener = TcpListener::bind(TCP_ADDR).await
        .unwrap_or_else(|e| { eprintln!("Cannot bind {TCP_ADDR}: {e}"); std::process::exit(1) });

    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                let id  = next_id.fetch_add(1, Ordering::Relaxed);
                let (reader, writer) = stream.into_split();
                let _ = tx.send(Event::ClientConnected(id, addr, reader, writer)).await;
            }
            Err(e) => eprintln!("TCP accept error: {e}"),
        }
    }
}

async fn client_reader(id: ClientId, mut reader: OwnedReadHalf, tx: mpsc::Sender<Event>) {
    let mut decoder = LineDecoder::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for line in decoder.feed(&buf[..n]) {
                    if tx.send(Event::ClientInput(id, line)).await.is_err() { return; }
                }
                if let Some((w, h)) = decoder.take_window_size()
                    && tx.send(Event::ClientWindow(id, w, h)).await.is_err()
                {
                    return;
                }
                let gmcp = decoder.take_gmcp();
                if !gmcp.is_empty() && tx.send(Event::ClientGmcp(id, gmcp)).await.is_err() {
                    return;
                }
            }
        }
    }
    if let Some(line) = decoder.finish() {
        let _ = tx.send(Event::ClientInput(id, line)).await;
    }
    let _ = tx.send(Event::ClientDropped(id)).await;
}

/// Exits normally (and closes the socket) once the client is removed and `rx`
/// drains. On a failed or stalled write it reports the client dropped, so the
/// game learns the player is gone instead of keeping a ghost.
async fn client_writer(
    id:     ClientId,
    mut writer: TcpWriter,
    mut rx: mpsc::Receiver<Vec<u8>>,
    events: mpsc::Sender<Event>,
) {
    while let Some(bytes) = rx.recv().await {
        match tokio::time::timeout(WRITE_TIMEOUT, writer.write_all(&bytes)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                let _ = events.send(Event::ClientDropped(id)).await;
                return;
            }
            Err(_) => {
                eprintln!("Client {id}: write timed out; closing.");
                let _ = events.send(Event::ClientDropped(id)).await;
                return;
            }
        }
    }
    let _ = writer.shutdown().await;
}

// --- Unix socket accept loop (one game connection at a time) ---

async fn unix_accept_loop(tx: mpsc::Sender<Event>) {
    let listener = UnixListener::bind(SOCKET_PATH)
        .unwrap_or_else(|e| { eprintln!("Cannot bind {SOCKET_PATH}: {e}"); std::process::exit(1) });

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (reader, writer) = stream.into_split();
                let _ = tx.send(Event::GameConnected(writer)).await;

                let tx2 = tx.clone();
                let mut lines = BufReader::new(reader).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    match serde_json::from_str::<GatewayMsg>(&line) {
                        Ok(msg) => { if tx2.send(Event::GameMsg(msg)).await.is_err() { break; } }
                        Err(e)  => eprintln!("Bad message from game: {e}"),
                    }
                }
                let _ = tx2.send(Event::GameDropped).await;
            }
            Err(e) => eprintln!("Unix accept error: {e}"),
        }
    }
}

// --- Helpers ---

/// Queues text for a client. A client whose queue is full is not reading and
/// is dropped, so the gateway never blocks on one slow connection.
fn write_client(
    clients: &mut HashMap<ClientId, ClientInfo>,
    game:    &Option<GameLink>,
    id:      ClientId,
    text:    &str,
) {
    let Some(info) = clients.get(&id) else { return };
    let bytes = colorize(text, info.color).into_bytes();
    send_client(clients, game, id, bytes);
}

/// Queues raw bytes for a client; see `write_client`.
fn send_client(
    clients: &mut HashMap<ClientId, ClientInfo>,
    game:    &Option<GameLink>,
    id:      ClientId,
    bytes:   Vec<u8>,
) {
    let Some(info) = clients.get(&id) else { return };
    if info.deliver_bytes(bytes) { return; }
    eprintln!("Client {id} is not reading its output; dropping.");
    if let Some(info) = clients.remove(&id) {
        info.kill();
    }
    if let Some(gw) = game {
        gw.send_control(GameMsg::Disconnect { client_id: id });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link_without_writer() -> (GameLink, mpsc::UnboundedReceiver<GameLine>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (GameLink { tx, pending_input: Arc::new(AtomicUsize::new(0)) }, rx)
    }

    #[tokio::test]
    async fn dead_game_writer_releases_queued_input_slots() {
        let (ours, theirs) = tokio::net::UnixStream::pair().unwrap();
        drop(theirs);
        let (_, writer) = ours.into_split();
        let (tx, rx) = mpsc::unbounded_channel();
        let link = GameLink { tx, pending_input: Arc::new(AtomicUsize::new(0)) };
        let mine = Arc::new(AtomicUsize::new(0));
        for i in 0..MAX_PENDING_INPUT_PER_CLIENT {
            link.send_input(1, format!("look {i}"), &mine).unwrap();
        }
        assert_eq!(link.send_input(1, "look".into(), &mine), Err(InputRefused::Busy));
        game_writer(writer, rx, Arc::clone(&link.pending_input)).await;
        assert_eq!(mine.load(Ordering::Relaxed), 0);
        assert_eq!(link.pending_input.load(Ordering::Relaxed), 0);
        assert_eq!(link.send_input(1, "look".into(), &mine), Err(InputRefused::Closed));
    }

    #[test]
    fn connections_per_address_are_capped() {
        let a = IpAddr::from([203, 0, 113, 5]);
        let b = IpAddr::from([203, 0, 113, 6]);
        let open = |n: usize| std::iter::repeat_n(a, n).chain(std::iter::once(b));
        assert!(!over_ip_limit(open(MAX_CONNECTIONS_PER_IP - 1), a));
        assert!(over_ip_limit(open(MAX_CONNECTIONS_PER_IP), a));
        assert!(!over_ip_limit(open(MAX_CONNECTIONS_PER_IP), b), "other addresses unaffected");
    }

    #[test]
    fn loopback_is_never_capped() {
        let local = IpAddr::from([127, 0, 0, 1]);
        assert!(!over_ip_limit(std::iter::repeat_n(local, 100), local));
    }

    #[test]
    fn input_is_queued_and_counted_per_client() {
        let (link, mut rx) = link_without_writer();
        let mine = Arc::new(AtomicUsize::new(0));
        assert_eq!(link.send_input(1, "look".into(), &mine), Ok(()));
        assert_eq!(mine.load(Ordering::Relaxed), 1);
        assert_eq!(link.pending_input.load(Ordering::Relaxed), 1);
        let (line, counter) = rx.try_recv().unwrap();
        assert!(counter.is_some());
        assert!(line.ends_with('\n') && line.contains("\"look\""));
    }

    #[test]
    fn flooding_client_is_throttled_but_others_are_not() {
        let (link, _rx) = link_without_writer();
        let flooder = Arc::new(AtomicUsize::new(0));
        let other   = Arc::new(AtomicUsize::new(0));
        for _ in 0..MAX_PENDING_INPUT_PER_CLIENT {
            assert_eq!(link.send_input(1, "spam".into(), &flooder), Ok(()));
        }
        assert_eq!(link.send_input(1, "spam".into(), &flooder), Err(InputRefused::Busy));
        assert_eq!(link.send_input(2, "look".into(), &other), Ok(()));
    }

    #[test]
    fn global_backstop_refuses_input() {
        let (link, _rx) = link_without_writer();
        link.pending_input.store(MAX_PENDING_INPUT, Ordering::Relaxed);
        let c = Arc::new(AtomicUsize::new(0));
        assert_eq!(link.send_input(1, "x".into(), &c), Err(InputRefused::Busy));
        assert_eq!(c.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn dead_link_reports_closed_and_does_not_leak_counts() {
        let (link, rx) = link_without_writer();
        drop(rx);
        let c = Arc::new(AtomicUsize::new(0));
        assert_eq!(link.send_input(1, "x".into(), &c), Err(InputRefused::Closed));
        assert_eq!(c.load(Ordering::Relaxed), 0);
        assert_eq!(link.pending_input.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn control_messages_bypass_input_caps() {
        let (link, mut rx) = link_without_writer();
        link.pending_input.store(MAX_PENDING_INPUT, Ordering::Relaxed);
        link.send_control(GameMsg::Disconnect { client_id: 1 });
        let (line, counter) = rx.try_recv().unwrap();
        assert!(counter.is_none());
        assert!(line.contains("disconnect"));
    }

    #[test]
    fn busy_notice_once_per_burst() {
        let mut b = BusyNotice::default();
        assert!(!b.on_input(false));
        assert!(b.on_input(true));
        assert!(!b.on_input(true));
        assert!(!b.on_input(true));
        assert!(!b.on_input(false));
        assert!(b.on_input(true));
    }

    #[tokio::test]
    async fn game_writer_writes_lines_and_releases_backlog() {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        let (_ar, aw) = a.into_split();
        let link = GameLink::connect(aw);
        let c = Arc::new(AtomicUsize::new(0));
        assert_eq!(link.send_input(3, "north".into(), &c), Ok(()));
        let mut lines = BufReader::new(b).lines();
        let got = tokio::time::timeout(Duration::from_secs(2), lines.next_line()).await.unwrap().unwrap().unwrap();
        assert!(got.contains("\"north\""));
        assert_eq!(c.load(Ordering::Relaxed), 0);
        assert_eq!(link.pending_input.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn client_writer_reports_drop_when_socket_fails() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        let (_sr, sw) = server.into_split();
        drop(client);
        let (out, out_rx) = mpsc::channel(4);
        let (events_tx, mut events_rx) = mpsc::channel(4);
        let task = tokio::spawn(client_writer(9, sw, out_rx, events_tx));
        // Writes to a closed peer fail after the first RST; keep sending until one does.
        for _ in 0..50 {
            if out.send(vec![b'x'; 65536]).await.is_err() { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let ev = tokio::time::timeout(Duration::from_secs(5), events_rx.recv()).await.unwrap();
        assert!(matches!(ev, Some(Event::ClientDropped(9))));
        let _ = task.await;
    }
}
