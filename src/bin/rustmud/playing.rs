use super::*;

pub(super) async fn on_command(
    client_id:    u32,
    input:        String,
    account_id:   String,
    character_id: String,
    permissions:  HashSet<Permission>,
    state:        &mut GameState,
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:    &tokio::sync::mpsc::Sender<Signal>,
) -> Option<SessionState> {
    if let Some(text) = rustmud::describe::edit_input(state, client_id, &input) {
        let text = state.page(client_id, text);
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id, permissions });
    }
    if let Some(text) = state.more_input(client_id, &input) {
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Some(SessionState::Playing { account_id, character_id, permissions });
    }
    let text = match parse(&input) {
        Ok(Command::Shutdown) => {
            if !has_perm(&permissions, Permission::Admin) {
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
            if !has_perm(&permissions, Permission::Dev) {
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
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                send(writer, GatewayMsg::Broadcast {
                    text: "\n*** The game is rebooting with a player reset. ***\n".to_string(),
                }).await;
                let _ = signal_tx.send(Signal::RebootRefresh).await;
                "Reboot refresh signal sent.\n\n{c}>{/} ".to_string()
            }
        }
        Ok(Command::EventLog(count)) => format!("{}\n{{c}}>{{/}} ", event_log(count, &permissions, state)),
        Ok(Command::Teleport(loc)) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = teleport(loc, client_id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
        }
        Ok(Command::GotoPlayer(name)) => {
            if !has_perm(&permissions, Permission::Admin) {
                "Permission denied.\n\n{c}>{/} ".to_string()
            } else {
                let output = rustmud::game::goto_player(&name, client_id, state);
                format!("{output}\n{{c}}>{{/}} ")
            }
        }
        Ok(Command::Set(args)) => {
            let output = rustmud::game::set::cmd_set(&args, &permissions, client_id, state);
            format!("{output}\n{{c}}>{{/}} ")
        }
        Ok(cmd @ (Command::OFind(_) | Command::MobGen(_) | Command::AreaInfo)) => {
            let output = builder_report(cmd, &permissions, client_id, state);
            format!("{output}\n{{c}}>{{/}} ")
        }
        Ok(Command::Quit) => {
            let (output, _) = execute(Command::Quit, client_id, state);
            send_outbox(state, writer).await;
            send(writer, GatewayMsg::Output { client_id, text: output }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            save_player(client_id, &character_id, state);
            state.remove_player(client_id);
            return None;
        }
        Ok(cmd) => {
            let (output, keep_playing) = execute(cmd, client_id, state);
            send_outbox(state, writer).await;
            if !keep_playing {
                send(writer, GatewayMsg::Output { client_id, text: output }).await;
                send(writer, GatewayMsg::Disconnect { client_id }).await;
                save_player(client_id, &character_id, state);
                state.remove_player(client_id);
                return None;
            }
            let prompt = if state.editing.contains_key(&client_id) { rustmud::describe::EDIT_PROMPT } else { "{c}>{/} " };
            format!("{output}\n{prompt}")
        }
        Err(e) => format!("{e}\n\n{{c}}>{{/}} "),
    };
    let text = state.page(client_id, text);
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::Playing { account_id, character_id, permissions })
}
