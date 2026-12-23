use super::*;

pub(super) const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(60);
const INTRO_BANNER: &str = r#"
{K}         .  *  .    .  *  .    .  *  .    .  *  .
     *  .    .  *  .    .  *  .    .  *  .    .  *{/}

{c}                   _______________
                .-'               '-.
              .'   .    *    .  *    '.
             /                         \
            |   .    ___________    .   |
            |       /           \       |
            |   .  |  (  {W}( * ){c}  )  .   |
            |       \___________/       |
            |   .                   .   |
             \                         /
              '.   .    *    .  *    .'
                '-._______________.-'{/}

{Y}                    T H E   E Y E{/}

{g}            A world waking. A light
                 that never sets.{/}

"#;

/// Sent from a command handler back to the main loop.
pub(super) enum Signal {
    Reboot,         // save + exit; gateway holds connections
    RebootRefresh,  // save at home + disconnect all + exit
    Shutdown,       // save + tell gateway to shut down + exit
}

pub(super) async fn connect_with_retry() -> UnixStream {
    loop {
        match UnixStream::connect(rustmud::instance::SOCKET_PATH).await {
            Ok(s)  => return s,
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
}

pub(super) async fn handle_msg(
    msg:       GameMsg,
    state:     &mut GameState,
    sessions:  &mut HashMap<u32, SessionState>,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx: &tokio::sync::mpsc::Sender<Signal>,
    auth_tx:   &AuthPool,
) {
    if let GameMsg::Connect { client_id, addr, .. } = &msg {
        match addr.parse::<SocketAddr>() {
            Ok(a)  => {
                auth_tx.ips.lock().unwrap().insert(*client_id, a.ip());
                state.client_ips.insert(*client_id, a.ip());
            }
            Err(_) => {
                auth_tx.ips.lock().unwrap().remove(client_id);
                state.client_ips.remove(client_id);
            }
        }
    }
    match msg {
        GameMsg::Connect { client_id, character_id: Some(cid), .. } => {
            match restore_character(client_id, &cid, state, sessions, writer, false).await {
                Ok(s)  => { sessions.insert(client_id, s); }
                Err(msg) => {
                    send(writer, GatewayMsg::Output { client_id, text: msg }).await;
                    send(writer, GatewayMsg::Disconnect { client_id }).await;
                }
            }
        }
        GameMsg::Connect { client_id, .. } => {
            sessions.insert(client_id, SessionState::NeedUsername);
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("{INTRO_BANNER}(Type 'quit' to leave.)\nUsername: "),
            }).await;
        }
        GameMsg::Input { client_id, line } => {
            if let Some(current) = sessions.remove(&client_id) {
                let next = dispatch(
                    client_id, line.trim().to_string(),
                    current, state, sessions, writer, signal_tx, auth_tx,
                ).await;
                if let Some(s) = next {
                    sessions.insert(client_id, s);
                }
            }
        }
        GameMsg::WindowSize { client_id, width, height } => {
            state.reported_windows.insert(client_id, (width, height));
        }
        GameMsg::GmcpReady { client_id } => {
            state.gmcp_clients.insert(client_id);
            state.gmcp_views.remove(&client_id);
        }
        GameMsg::Gmcp { client_id, message, data } => {
            if matches!(sessions.get(&client_id), Some(SessionState::Playing { .. })) {
                state.gmcp_request(client_id, &message, &data);
            }
        }
        GameMsg::Disconnect { client_id } => {
            eprintln!("Client {client_id} disconnected");
            state.client_ips.remove(&client_id);
            match sessions.remove(&client_id) {
                Some(SessionState::Playing { character_id, .. }) => save_player(client_id, &character_id, state),
                Some(SessionState::Authenticating { ticket }) => auth_tx.cancel(ticket),
                _ => {}
            }
            state.remove_player(client_id);
            state.gmcp_clients.remove(&client_id);
        }
    }
    auth_tx.forget_gone(sessions);
    state.reported_windows.retain(|id, _| sessions.contains_key(id));
    state.more.retain(|id, _| sessions.contains_key(id));
    send_gmcp(state, writer).await;
}

/// Connects to the gateway and runs the game until it shuts down,
/// reconnecting whenever the gateway goes away.
pub(super) async fn run(mut state: GameState, mut save: WorldSave, ai: AiRunner) {
    let mut sessions: HashMap<u32, SessionState> = HashMap::new();

    eprintln!("Game loop started. Connecting to gateway at {}...", rustmud::instance::SOCKET_PATH);

    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .unwrap_or_else(|e| {
            eprintln!("Could not install SIGTERM handler: {e}");
            std::process::exit(1);
        });
    let mut autosave = tokio::time::interval_at(
        tokio::time::Instant::now() + AUTOSAVE_INTERVAL,
        AUTOSAVE_INTERVAL,
    );
    autosave.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut clock_tick = tokio::time::interval(Duration::from_secs(state.time_cfg.tick_seconds));
    clock_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut blaze_tick = tokio::time::interval(Duration::from_millis(1500));
    blaze_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut combat_tick = tokio::time::interval(Duration::from_secs(rustmud::game::COMBAT_PULSE_SECS));
    combat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let (signal_tx, mut signal_rx) = tokio::sync::mpsc::channel::<Signal>(4);
    let (auth_done_tx, mut auth_rx) = tokio::sync::mpsc::channel::<AuthDone>(64);
    let auth_tx = AuthPool::new(auth_done_tx);
    let (ai_tx, mut ai_rx) = tokio::sync::mpsc::channel::<AiReply>(64);

    'outer: loop {
        let stream = tokio::select! {
            s = connect_with_retry() => s,
            _ = &mut ctrl_c => {
                final_save(&state, &sessions, &mut save, false);
                eprintln!("State saved. Shutting down.");
                break 'outer;
            }
            _ = sigterm.recv() => {
                final_save(&state, &sessions, &mut save, false);
                eprintln!("SIGTERM received. State saved. Shutting down.");
                break 'outer;
            }
        };
        eprintln!("Connected to gateway.");

        let (reader, mut writer) = stream.into_split();
        let mut lines = BufReader::new(reader).lines();

        loop {
            tokio::select! {
                biased;

                _ = &mut ctrl_c => {
                    final_save(&state, &sessions, &mut save, false);
                    eprintln!("State saved. Shutting down.");
                    break 'outer;
                }

                _ = sigterm.recv() => {
                    final_save(&state, &sessions, &mut save, false);
                    eprintln!("SIGTERM received. State saved. Shutting down.");
                    break 'outer;
                }

                _ = autosave.tick() => {
                    do_save(&state, &sessions, &mut save, false);
                }

                _ = clock_tick.tick() => {
                    for (area, stage) in state.tick() {
                        eprintln!("Area {},{}:{} is now {stage:?}.", area.zone.q, area.zone.r, area.area_id);
                    }
                    // The hour changes without any player acting.
                    send_gmcp(&mut state, &mut writer).await;
                }

                _ = blaze_tick.tick(), if !state.pending_blazes.is_empty() => {
                    rustmud::game::tick_blazes(&mut state);
                    send_outbox(&mut state, &mut writer).await;
                    send_gmcp(&mut state, &mut writer).await;
                }

                _ = combat_tick.tick(), if rustmud::game::any_fighting(&state) => {
                    rustmud::game::tick_combat(&mut state);
                    send_outbox(&mut state, &mut writer).await;
                    send_gmcp(&mut state, &mut writer).await;
                }

                Some(signal) = signal_rx.recv() => {
                    match signal {
                        Signal::Reboot => {
                            final_save(&state, &sessions, &mut save, false);
                            eprintln!("Rebooting game...");
                            std::process::exit(0);
                        }
                        Signal::RebootRefresh => {
                            final_save(&state, &sessions, &mut save, true);
                            send(&mut writer, GatewayMsg::DisconnectAll {
                                message: "{*}{R}Game is rebooting. Reconnect to continue.{/}".to_string(),
                            }).await;
                            eprintln!("Rebooting with player reset...");
                            std::process::exit(0);
                        }
                        Signal::Shutdown => {
                            final_save(&state, &sessions, &mut save, false);
                            send(&mut writer, GatewayMsg::Shutdown).await;
                            eprintln!("Shutting down.");
                            std::process::exit(0);
                        }
                    }
                }

                Some(done) = auth_rx.recv() => {
                    let client_id = done.client_id;
                    on_auth_done(done, &mut state, &mut sessions, &mut writer, &auth_tx).await;
                    // Typed-ahead lines go on only past the password prompts: never
                    // into a password prompt, where they would count as a guess. A
                    // line may itself lead back to one, so check before each.
                    for line in auth_tx.take_held(client_id) {
                        if !sessions.get(&client_id).is_some_and(|s| !s.asks_for_credentials()) {
                            break;
                        }
                        handle_msg(GameMsg::Input { client_id, line }, &mut state, &mut sessions, &mut writer,
                                   &signal_tx, &auth_tx).await;
                    }
                    auth_tx.forget_gone(&sessions);
                    send_outbox(&mut state, &mut writer).await;
                    send_gmcp(&mut state, &mut writer).await;
                }

                Some(reply) = ai_rx.recv() => {
                    if matches!(reply.purpose, rustmud::ai::Purpose::BlazeArea { .. }) {
                        rustmud::game::on_blaze_reply(&mut state, reply);
                        rustmud::game::tick_blazes(&mut state);
                    } else {
                        match characters::creation_request(&reply) {
                            Some(request) => characters::on_creation_reply(reply, request, &mut state, &mut sessions, &mut writer).await,
                            None          => rustmud::describe::on_reply(&mut state, reply),
                        }
                    }
                    send_outbox(&mut state, &mut writer).await;
                    send_gmcp(&mut state, &mut writer).await;
                }

                result = lines.next_line() => {
                    match result {
                        Ok(Some(line)) => {
                            let msg: GameMsg = match serde_json::from_str(&line) {
                                Ok(m)  => m,
                                Err(e) => { eprintln!("Bad message: {e}"); continue; }
                            };
                            handle_msg(msg, &mut state, &mut sessions, &mut writer, &signal_tx, &auth_tx).await;
                            // Events such as a login, logout or teleport leave lines for others.
                            send_outbox(&mut state, &mut writer).await;
                        }
                        _ => break,
                    }
                }
            }
            ai.start(&mut state, &ai_tx);
        }

        eprintln!("Gateway disconnected. Reconnecting...");
        do_save(&state, &sessions, &mut save, false);
        state.drop_all_connections();
        sessions.clear();
        auth_tx.cancel_all();
        auth_tx.ips.lock().unwrap().clear();
    }
}
