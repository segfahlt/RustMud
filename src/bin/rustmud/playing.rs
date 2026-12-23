use super::*;

pub(super) async fn on_command(
    client_id:    u32,
    input:        String,
    account_id:   String,
    character_id: String,
    state:        &mut GameState,
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:    &tokio::sync::mpsc::Sender<Signal>,
) -> Option<SessionState> {
    if let Some(text) = rustmud::describe::edit_input(state, client_id, &input) {
        let text = state.page(client_id, text);
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id });
    }
    if let Some(text) = state.more_input(client_id, &input) {
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id });
    }
    let parsed = parse(&input).map(|cmd| resolve_exit(cmd, client_id, state));
    // Only the server commands below read this; anything else is never allowed by it.
    let allowed = parsed.as_ref().ok().is_some_and(|cmd| may_run_server_command(cmd, client_id, state));
    let text = match parsed {
        Ok(Command::Shutdown) => {
            if !allowed {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is shutting down. Goodbye! ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::Shutdown).await;
                "Shutdown signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::Reboot) => {
            if !allowed {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is rebooting. Hold tight... ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::Reboot).await;
                "Reboot signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::RebootRefresh) => {
            if !allowed {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is rebooting with a player reset. ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::RebootRefresh).await;
                "Reboot refresh signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::Quit) => {
            let (output, _) = execute_caught(Command::Quit, client_id, state);
            send_outbox(state, writer).await;
            send(writer, GatewayMsg::Output { client_id, text: output }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            save_player(client_id, &character_id, state);
            state.remove_player(client_id);
            return None;
        }
        Ok(cmd) => {
            let (output, keep_playing) = execute_caught(cmd, client_id, state);
            send_outbox(state, writer).await;
            if !keep_playing {
                send(writer, GatewayMsg::Output { client_id, text: output }).await;
                send(writer, GatewayMsg::Disconnect { client_id }).await;
                save_player(client_id, &character_id, state);
                state.remove_player(client_id);
                return None;
            }
            let prompt = if state.editing.contains_key(&client_id) {
                rustmud::describe::EDIT_PROMPT.to_string()
            } else {
                rustmud::game::render_prompt(client_id, state)
            };
            format!("{output}\n{prompt}")
        }
        Err(e) => format!("{e}\n\n{}", rustmud::game::render_prompt(client_id, state)),
    };
    let text = state.page(client_id, text);
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::Playing { account_id, character_id })
}
