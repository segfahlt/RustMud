use super::*;

const MAX_PASSWORD_ATTEMPTS: u8 = 3;

/// Rounds up to whole minutes, so a player is never told to retry too early.
fn minutes_text(d: Duration) -> String {
    match d.as_secs().div_ceil(60) {
        0 | 1 => "a minute".to_string(),
        n     => format!("{n} minutes"),
    }
}

pub(super) const ACCOUNT_UNREADABLE: &str =
    "That account can't be loaded right now. Please contact an admin.\nUsername: ";

pub(super) async fn on_username(
    client_id: u32,
    input:     String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_username(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Username must be 3–24 letters (A–Z) or numbers. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedUsername);
    }
    let id = input.to_lowercase();
    match load_account(Path::new(ACCOUNTS_DIR), &id) {
        Ok(Some(_)) => {
            send(writer, GatewayMsg::Output { client_id, text: "Password: ".to_string() }).await;
            Some(SessionState::NeedPassword { username: id, failures: 0 })
        }
        Ok(None) => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Creating new account '{input}'.\nChoose a password (min 8 chars): "),
            }).await;
            Some(SessionState::NeedNewPassword { username: id })
        }
        Err(e) => {
            eprintln!("Could not load account '{id}': {e}");
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            Some(SessionState::NeedUsername)
        }
    }
}

pub(super) async fn on_password(
    client_id: u32,
    input:     String,
    username:  String,
    failures:  u8,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    let account = match load_account(Path::new(ACCOUNTS_DIR), &username) {
        Ok(Some(a)) => a,
        Ok(None) => {
            send(writer, GatewayMsg::Output { client_id, text: "Username: ".to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
        Err(e) => {
            eprintln!("Could not load account '{username}': {e}");
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    let ip = auth_tx.ip_of(client_id);
    let ticket = auth_tx.begin();
    let verdict = auth_tx.guard.lock().unwrap().check(ticket, ip, &username, Instant::now());
    if !matches!(verdict, Verdict::Go { .. }) {
        auth_tx.cancel(ticket);
    }
    let wait = match verdict {
        Verdict::Go { wait } => wait,
        Verdict::IpBlocked { retry_in } => {
            eprintln!("Refused password attempt for '{username}' from {ip:?}: too many recent failures");
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Too many failed logins from your address. Try again in {}.\n",
                    minutes_text(retry_in)),
            }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            return None;
        }
        Verdict::IpBusy => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Too many logins are being checked from your address. Try again in a minute.\nUsername: ".to_string(),
            }).await;
            return Some(SessionState::NeedUsername);
        }
        Verdict::AccountBusy { retry_in } => {
            eprintln!("Refused password attempt for '{username}': account under repeated failed logins");
            send(writer, GatewayMsg::Output {
                client_id,
                text: format!("Too many recent failed logins for this account. Try again in {}.\nUsername: ",
                    minutes_text(retry_in)),
            }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    if !wait.is_zero() {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "This account has had many failed logins; checking your password may take a moment.\n".to_string(),
        }).await;
    }
    Some(auth_tx.run(ticket, client_id, wait, move || {
        let ok = verify_password(&input, &account.password_hash);
        AuthOutcome::Login { account, ok, failures }
    }))
}

pub(super) async fn on_new_password(
    client_id: u32,
    input:     String,
    username:  String,
    writer:    &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    if input.len() < 8 {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Password must be at least 8 characters. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedNewPassword { username });
    }
    Some(auth_tx.run_now(client_id, move || {
        let hash = hash_password(&input);
        AuthOutcome::Hashed { username, hash }
    }))
}

pub(super) fn on_confirm_password(
    client_id: u32,
    input:     String,
    username:  String,
    hash:      String,
    auth_tx:   &AuthPool,
) -> Option<SessionState> {
    Some(auth_tx.run_now(client_id, move || {
        let ok = verify_password(&input, &hash);
        AuthOutcome::Confirmed { username, hash, ok }
    }))
}

/// Applies a finished password hash/check. Ignored if the client has gone or
/// is no longer waiting on it (e.g. it disconnected while the check ran).
pub(super) async fn on_auth_done(
    done:     AuthDone,
    state:    &mut GameState,
    sessions: &mut HashMap<u32, SessionState>,
    writer:   &mut tokio::net::unix::OwnedWriteHalf,
    auth_tx:  &AuthPool,
) {
    let client_id = done.client_id;
    let waiting = matches!(sessions.get(&client_id),
        Some(SessionState::Authenticating { ticket }) if *ticket == done.ticket);
    if let (true, AuthOutcome::Login { ok, .. }) = (waiting, &done.outcome) {
        auth_tx.guard.lock().unwrap().finish(done.ticket, *ok, Instant::now());
    }
    auth_tx.cancel(done.ticket);
    if !waiting {
        return;
    }
    let next = match done.outcome {
        AuthOutcome::Failed => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Something went wrong checking that password. Please try again.\nUsername: ".to_string(),
            }).await;
            Some(SessionState::NeedUsername)
        }
        AuthOutcome::Login { account, ok: true, .. } => {
            let text = char_select_screen(&account, state);
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id: account.username })
        }
        AuthOutcome::Login { account, ok: false, failures } => {
            let failures = failures + 1;
            eprintln!("Failed login for '{}' from client {client_id} ({failures}/{MAX_PASSWORD_ATTEMPTS})",
                account.username);
            if failures >= MAX_PASSWORD_ATTEMPTS {
                send(writer, GatewayMsg::Output {
                    client_id,
                    text: "Too many failed attempts. Goodbye.\n".to_string(),
                }).await;
                send(writer, GatewayMsg::Disconnect { client_id }).await;
                None
            } else {
                send(writer, GatewayMsg::Output {
                    client_id,
                    text: "Wrong password. Try again: ".to_string(),
                }).await;
                Some(SessionState::NeedPassword { username: account.username, failures })
            }
        }
        AuthOutcome::Hashed { username, hash } => {
            send(writer, GatewayMsg::Output { client_id, text: "Confirm password: ".to_string() }).await;
            Some(SessionState::NeedPasswordConfirm { username, hash })
        }
        AuthOutcome::Confirmed { username, ok: false, .. } => {
            send(writer, GatewayMsg::Output {
                client_id,
                text: "Passwords don't match. Choose a password: ".to_string(),
            }).await;
            Some(SessionState::NeedNewPassword { username })
        }
        AuthOutcome::Confirmed { username, hash, ok: true } => {
            let account = AccountFile {
                username:      username.clone(),
                password_hash: hash,
                characters:    vec![],
            };
            match create_account(Path::new(ACCOUNTS_DIR), &account) {
                Ok(()) => {
                    let text = char_select_screen(&account, state);
                    send(writer, GatewayMsg::Output { client_id, text }).await;
                    Some(SessionState::CharacterSelect { account_id: username })
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    send(writer, GatewayMsg::Output {
                        client_id,
                        text: "Sorry, that username was just taken. Username: ".to_string(),
                    }).await;
                    Some(SessionState::NeedUsername)
                }
                Err(e) => {
                    eprintln!("Could not create account '{username}': {e}");
                    send(writer, GatewayMsg::Output {
                        client_id,
                        text: "Could not create the account. Please try again later.\nUsername: ".to_string(),
                    }).await;
                    Some(SessionState::NeedUsername)
                }
            }
        }
    };
    match next {
        Some(s) => { sessions.insert(client_id, s); }
        None    => { sessions.remove(&client_id); }
    }
}

// ASCII only: a Cyrillic "А" looks exactly like a Latin "A", so any Unicode
// letter would let one player pass as another under a different save file.
pub(super) fn is_valid_username(s: &str) -> bool {
    (3..=24).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric()) && !s.eq_ignore_ascii_case("quit")
}

#[cfg(test)]
mod tests {
    use super::*;
    
    

    #[test]
    fn minutes_text_rounds_up() {
        assert_eq!(minutes_text(Duration::from_secs(0)), "a minute");
        assert_eq!(minutes_text(Duration::from_secs(59)), "a minute");
        assert_eq!(minutes_text(Duration::from_secs(61)), "2 minutes");
        assert_eq!(minutes_text(Duration::from_secs(15 * 60)), "15 minutes");
    }
}
