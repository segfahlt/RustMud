use super::*;

/// Where one connected client is, from the username prompt to playing.
pub(super) enum SessionState {
    NeedUsername,
    NeedPassword        { username: String, failures: u8 },
    /// A password hash or check is running off the game loop; input is held
    /// and replayed when the `AuthDone` carrying this ticket arrives.
    Authenticating { ticket: u64 },
    NeedNewPassword     { username: String },
    NeedPasswordConfirm { username: String, hash: String },
    CharacterSelect     { account_id: String },
    DeleteWhich         { account_id: String },
    DeleteConfirm       { account_id: String, character: CharacterRef },
    /// `draft` is kept when the chosen name was taken during creation, so only
    /// the name has to be chosen again.
    NeedCharName        { account_id: String, draft: Option<Box<Draft>> },
    Creating            { account_id: String, draft: Box<Draft> },
    Playing             { account_id: String, character_id: String },
}

impl SessionState {
    /// Waiting for a username or password, or for a check of one.
    pub(super) fn asks_for_credentials(&self) -> bool {
        matches!(self, SessionState::NeedUsername | SessionState::NeedPassword { .. }
            | SessionState::Authenticating { .. } | SessionState::NeedNewPassword { .. }
            | SessionState::NeedPasswordConfirm { .. })
    }
}

pub(super) async fn dispatch(
    client_id:  u32,
    input:      String,
    current:    SessionState,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
    signal_tx:  &tokio::sync::mpsc::Sender<Signal>,
    auth_tx:    &AuthPool,
) -> Option<SessionState> {
    if quits_before_playing(&current, &input, &state.creation) {
        if let SessionState::Authenticating { ticket } = current {
            auth_tx.cancel(ticket);
        }
        send(writer, GatewayMsg::Output { client_id, text: "Goodbye.\n".to_string() }).await;
        send(writer, GatewayMsg::Disconnect { client_id }).await;
        return None;
    }
    match current {
        SessionState::NeedUsername =>
            on_username(client_id, input, writer).await,
        SessionState::NeedPassword { username, failures } =>
            on_password(client_id, input, username, failures, writer, auth_tx).await,
        SessionState::Authenticating { ticket } => {
            auth_tx.hold(client_id, input);
            Some(SessionState::Authenticating { ticket })
        }
        SessionState::NeedNewPassword { username } =>
            on_new_password(client_id, input, username, writer, auth_tx).await,
        SessionState::NeedPasswordConfirm { username, hash } =>
            on_confirm_password(client_id, input, username, hash, auth_tx),
        SessionState::CharacterSelect { account_id } =>
            on_char_select(client_id, input, account_id, state, sessions, writer).await,
        SessionState::DeleteWhich { account_id } =>
            on_delete_which(client_id, input, account_id, state, writer).await,
        SessionState::DeleteConfirm { account_id, character } =>
            on_delete_confirm(client_id, input, account_id, character, state, writer).await,
        SessionState::NeedCharName { account_id, draft } =>
            on_char_name(client_id, input, account_id, draft, state, writer).await,
        SessionState::Creating { account_id, draft } =>
            on_creating(client_id, input, account_id, draft, state, sessions, writer).await,
        SessionState::Playing { account_id, character_id } =>
            on_command(client_id, input, account_id, character_id, state, writer, signal_tx).await,
    }
}

/// `quit` closes the connection at any login or creation prompt. It cannot be
/// a password (8 characters minimum). It is left alone while playing (the
/// game's own `quit` runs) and while the player writes free text (an item,
/// the notable feature, what others notice), where it may be part of what they wrote.
fn quits_before_playing(current: &SessionState, input: &str, cfg: &CreationConfig) -> bool {
    let writing = matches!(current, SessionState::Creating { draft, .. } if draft.is_writing(cfg));
    input.trim().eq_ignore_ascii_case("quit") && !writing && !matches!(current, SessionState::Playing { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    
    use rustmud::creation::Step;

    #[test]
    fn typed_ahead_lines_never_go_to_a_credentials_prompt() {
        for state in [
            SessionState::NeedUsername,
            SessionState::NeedPassword { username: "a".into(), failures: 1 },
            SessionState::Authenticating { ticket: 1 },
            SessionState::NeedNewPassword { username: "a".into() },
            SessionState::NeedPasswordConfirm { username: "a".into(), hash: "h".into() },
        ] {
            assert!(state.asks_for_credentials());
        }
        assert!(!SessionState::CharacterSelect { account_id: "a".into() }.asks_for_credentials());
    }

    #[test]
    fn quit_leaves_from_any_login_prompt() {
        for state in [
            SessionState::NeedUsername,
            SessionState::NeedPassword { username: "a".into(), failures: 0 },
            SessionState::CharacterSelect { account_id: "a".into() },
            SessionState::Creating { account_id: "a".into(), draft: Box::new(Draft::new("Ann")) },
        ] {
            assert!(quits_before_playing(&state, " QUIT ", &CreationConfig::default()));
            assert!(!quits_before_playing(&state, "quitter", &CreationConfig::default()));
        }
    }

    #[test]
    fn quit_while_describing_an_item_is_part_of_the_answer() {
        let mut draft = Draft::new("Ann");
        draft.step = Step::Describe(0);
        let writing = SessionState::Creating { account_id: "a".into(), draft: Box::new(draft) };
        assert!(!quits_before_playing(&writing, "quit", &CreationConfig::default()));
    }

    #[test]
    fn quit_while_playing_is_left_to_the_game() {
        let playing = SessionState::Playing {
            account_id: "a".into(), character_id: "c".into(),
        };
        assert!(!quits_before_playing(&playing, "quit", &CreationConfig::default()));
    }
}
