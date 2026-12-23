use super::*;

pub(super) async fn on_char_select(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(a)) => a,
        other => {
            if let Err(e) = other {
                eprintln!("Could not load account '{account_id}': {e}");
            }
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            return Some(SessionState::NeedUsername);
        }
    };
    let lower = input.to_lowercase();

    if lower == "n" {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Character name (letters A–Z only, 3–24 chars): ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft: None });
    }

    if lower == "d" {
        if account.characters.is_empty() {
            let text = format!("You have no characters to delete.\n{}", char_select_screen(&account, state));
            send(writer, GatewayMsg::Output { client_id, text }).await;
            return Some(SessionState::CharacterSelect { account_id });
        }
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Delete which character? Type its number, or press Enter to go back: ".to_string(),
        }).await;
        return Some(SessionState::DeleteWhich { account_id });
    }
    if let Some(rest) = lower.strip_prefix("d ") {
        return on_delete_which(client_id, rest.trim().to_string(), account_id, state, writer).await;
    }

    if let Ok(num) = lower.parse::<usize>() {
        if num >= 1 && num <= account.characters.len() {
            let char_ref = account.characters[num - 1].clone();
            if !character_belongs_to(Path::new(CHARS_DIR), &char_ref.id, &account_id) {
                eprintln!("Account '{account_id}' lists '{}', whose character file is missing or not theirs", char_ref.id);
                let text = format!("That character is not available.\n{}", char_select_screen(&account, state));
                send(writer, GatewayMsg::Output { client_id, text }).await;
                return Some(SessionState::CharacterSelect { account_id });
            }
            let takeover = state.client_for_character(&char_ref.id).is_some();
            match restore_character(client_id, &char_ref.id, state, sessions, writer, false).await {
                Ok(s) => {
                    if !takeover {
                        report_login(client_id, &account_id, state);
                    }
                    send(writer, GatewayMsg::Authenticated {
                        client_id,
                        character_id: char_ref.id,
                    }).await;
                    return Some(s);
                }
                Err(msg) => {
                    let text = format!("{msg}\n{}", char_select_screen(&account, state));
                    send(writer, GatewayMsg::Output { client_id, text }).await;
                    return Some(SessionState::CharacterSelect { account_id });
                }
            }
        }
    }

    let text = format!("Invalid choice.\n\n{}", char_select_screen(&account, state));
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::CharacterSelect { account_id })
}

/// The character a number on the character list stands for.
fn character_by_number<'a>(account: &'a AccountFile, input: &str) -> Option<&'a CharacterRef> {
    let n = input.trim().parse::<usize>().ok()?;
    account.characters.get(n.checked_sub(1)?)
}

/// Back to the character list with a note, or to the login if the account is unreadable.
async fn back_to_select(
    client_id:  u32,
    note:       &str,
    account_id: String,
    state:      &GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(account)) => {
            let text = format!("{note}{}", char_select_screen(&account, state));
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id })
        }
        _ => {
            send(writer, GatewayMsg::Output { client_id, text: ACCOUNT_UNREADABLE.to_string() }).await;
            Some(SessionState::NeedUsername)
        }
    }
}

pub(super) async fn on_delete_which(
    client_id:  u32,
    input:      String,
    account_id: String,
    state:      &GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let account = load_account(Path::new(ACCOUNTS_DIR), &account_id).ok().flatten();
    let Some(character) = account.as_ref().and_then(|a| character_by_number(a, &input)).cloned() else {
        let note = if input.trim().is_empty() { "" } else { "Invalid choice.\n" };
        return back_to_select(client_id, note, account_id, state, writer).await;
    };
    send(writer, GatewayMsg::Output {
        client_id,
        text: format!(
            "{{R}}Delete {name} permanently?{{/}}\n\
             {name}, everything they carry and every item bound to them will be destroyed.\n\
             {{R}}This cannot be undone.{{/}} The name {name} will become available to other players.\n\
             Type {{W}}{name}{{/}} to confirm, or anything else to keep them: ",
            name = character.name,
        ),
    }).await;
    Some(SessionState::DeleteConfirm { account_id, character })
}

pub(super) async fn on_delete_confirm(
    client_id:  u32,
    input:      String,
    account_id: String,
    character:  CharacterRef,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if let Some(note) = delete_refusal(&input, &character, state) {
        return back_to_select(client_id, &note, account_id, state, writer).await;
    }
    let deleted = delete_character(
        Path::new(ACCOUNTS_DIR), Path::new(CHARS_DIR), Path::new(PLAYERS_DIR), &account_id, &character.id,
    );
    if let Err(e) = deleted {
        eprintln!("Could not delete character '{}': {e}", character.id);
        let note = if e.kind() == std::io::ErrorKind::PermissionDenied {
            "That character is not available.\n"
        } else {
            "The character could not be deleted. Please contact an admin.\n"
        };
        return back_to_select(client_id, note, account_id, state, writer).await;
    }
    let destroyed = purge_bound(&character.id, state);
    state.forget_character(&character.id);
    eprintln!("Character '{}' deleted by account '{account_id}'; {destroyed} bound item(s) destroyed", character.id);
    let note = format!("{} has been deleted.\n", character.name);
    back_to_select(client_id, &note, account_id, state, writer).await
}

/// Why a confirmed delete must not go ahead, if it must not.
fn delete_refusal(input: &str, character: &CharacterRef, state: &GameState) -> Option<String> {
    if input.trim().to_lowercase() != character.name.to_lowercase() {
        return Some("Not deleted.\n".to_string());
    }
    // Deleting the files under a live session would let its next save bring them back.
    if state.client_for_character(&character.id).is_some() {
        return Some(format!("{} is logged in on another connection. Quit that session first.\n", character.name));
    }
    None
}

/// Destroys every item bound to `owner`, online and in saved characters. Run on
/// delete, and again when a new character takes the id: a new character owns
/// nothing yet, so this also catches items a crash or a failed write left behind.
fn purge_bound(owner: &str, state: &mut GameState) -> usize {
    let purge = remove_bound_from_saves(Path::new(PLAYERS_DIR), owner);
    for file in &purge.failed {
        eprintln!("Could not check {file} for items bound to '{owner}'");
    }
    state.remove_bound(owner) + purge.removed
}

pub(super) async fn on_char_name(
    client_id:  u32,
    input:      String,
    account_id: String,
    draft:      Option<Box<Draft>>,
    state:      &mut GameState,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    if !is_valid_char_name(&input) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "Name must be 3–24 letters (A–Z) only. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft });
    }
    if character_name_taken(Path::new(CHARS_DIR), &input.to_lowercase()) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "That name is taken. Try again: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft });
    }
    let mut draft = named_draft(draft, input);
    if state.ai.has_use(rustmud::describe::USE) {
        draft.enable_ai_description();
    }
    let text = draft.screen(&state.creation, &state.stats_cfg, &state.world.object_registry);
    send(writer, GatewayMsg::Output { client_id, text }).await;
    Some(SessionState::Creating { account_id, draft })
}

pub(super) async fn on_creating(
    client_id:  u32,
    input:      String,
    account_id: String,
    mut draft:  Box<Draft>,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    match draft.input(&input, &state.creation, &state.stats_cfg, &state.world.object_registry) {
        Outcome::Continue(mut text) => {
            let now = rustmud::clock::unix_ms_now();
            if let Some(refused) = send_creation_description(client_id, &account_id, &mut draft, state, now) {
                text = refused;
            }
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::Creating { account_id, draft })
        }
        Outcome::Cancel => {
            let text = match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
                Ok(Some(account)) => format!("Character not created.\n{}", char_select_screen(&account, state)),
                _                 => ACCOUNT_UNREADABLE.to_string(),
            };
            send(writer, GatewayMsg::Output { client_id, text }).await;
            Some(SessionState::CharacterSelect { account_id })
        }
        Outcome::Finish => finish_character(client_id, account_id, *draft, state, sessions, writer).await,
    }
}

/// Who a creation description is for. Connection numbers start again when
/// the gateway restarts, so the account and name are checked as well.
fn creation_key(account_id: &str, draft: &Draft) -> String {
    format!("creation:{account_id}:{}", draft.name.to_lowercase())
}

/// Sends the description request the player just asked for, if any. Returns
/// the screen to show instead when the account's hourly limit refuses it.
fn send_creation_description(client_id: u32, account_id: &str, draft: &mut Draft, state: &mut GameState, now: u64)
    -> Option<String>
{
    let request = draft.take_description_request()?;
    if let Some(wait) = rustmud::describe::creation_limit(state, account_id, now) {
        draft.description_reply(request, Err(format!("{wait} Type skip to have one written when you arrive.")));
        return Some(draft.screen(&state.creation, &state.stats_cfg, &state.world.object_registry));
    }
    let (system, user) = draft.description_prompt(&state.creation, &state.world.object_registry);
    state.ai_queue.push(rustmud::ai::AiRequest {
        use_name: rustmud::describe::USE.to_string(),
        client_id,
        character_id: creation_key(account_id, draft),
        purpose: rustmud::ai::Purpose::CreationDescription { request },
        system,
        user,
    });
    None
}

/// Hands a description written during creation to the player still waiting
/// for it, and returns the screen to show them. A request that waited for
/// this one to come back goes out now.
fn apply_creation_reply(reply: rustmud::ai::AiReply, request: u64, state: &mut GameState,
                        sessions: &mut HashMap<u32, SessionState>, now: u64) -> Option<String> {
    let client_id = reply.client_id;
    // Request numbers are never shared between drafts, so the number alone
    // frees the draft to send its next one, even after a rename or a taken name.
    match sessions.get_mut(&client_id) {
        Some(SessionState::Creating { draft, .. }) => draft.reply_arrived(request),
        Some(SessionState::NeedCharName { draft: Some(draft), .. }) => draft.reply_arrived(request),
        _ => {}
    }
    let Some(SessionState::Creating { account_id, draft }) = sessions.get_mut(&client_id) else { return None };
    if reply.character_id != creation_key(account_id, draft) {
        return None;
    }
    let result = reply.result.map_err(|_| "Your description couldn't be written just now.".to_string());
    let answered = draft.description_reply(request, result);
    if let Some(refused) = send_creation_description(client_id, account_id, draft, state, now) {
        return Some(refused);
    }
    answered.then(|| draft.screen(&state.creation, &state.stats_cfg, &state.world.object_registry))
}

/// The creation request a reply answers, if it is one: such replies go to the
/// creation session, not to a player in the game.
pub(super) fn creation_request(reply: &rustmud::ai::AiReply) -> Option<u64> {
    match reply.purpose {
        rustmud::ai::Purpose::CreationDescription { request } => Some(request),
        _ => None,
    }
}

pub(super) async fn on_creation_reply(
    reply:    rustmud::ai::AiReply,
    request:  u64,
    state:    &mut GameState,
    sessions: &mut HashMap<u32, SessionState>,
    writer:   &mut tokio::net::unix::OwnedWriteHalf,
) {
    let client_id = reply.client_id;
    if let Some(text) = apply_creation_reply(reply, request, state, sessions, unix_ms_now()) {
        send(writer, GatewayMsg::Output { client_id, text }).await;
    }
}

/// A new character arrives with the description accepted at creation, or
/// with their facts kept for the one the game writes.
fn give_description(client_id: u32, draft: &Draft, state: &mut GameState) {
    if let Some(p) = state.players.get_mut(&client_id) {
        match draft.description() {
            Some(text) => p.description = Some(text.to_string()),
            None       => p.description_facts = draft.facts.clone(),
        }
    }
    rustmud::describe::ensure_description(state, client_id);
}

async fn finish_character(
    client_id:  u32,
    account_id: String,
    draft:      Draft,
    state:      &mut GameState,
    sessions:   &mut HashMap<u32, SessionState>,
    writer:     &mut tokio::net::unix::OwnedWriteHalf,
) -> Option<SessionState> {
    let input = draft.name.clone();
    let char_id = input.to_lowercase();
    // Someone else may have taken the name while this player was choosing.
    if character_name_taken(Path::new(CHARS_DIR), &char_id) {
        send(writer, GatewayMsg::Output {
            client_id,
            text: "That name was taken while you were choosing. Pick another name: ".to_string(),
        }).await;
        return Some(SessionState::NeedCharName { account_id, draft: Some(Box::new(draft)) });
    }
    let profession = draft.profession.map(|n| state.creation.professions[n].clone());

    let owner_file = Path::new(rustmud::roles::OWNER_FILE);
    let is_owner = rustmud::roles::new_character_owns(&account_id, Path::new(CHARS_DIR), Path::new(ACCOUNTS_DIR), owner_file);
    // The first character on a server owns it (design/roles.md).
    let roles: std::collections::BTreeSet<String> = if is_owner {
        [rustmud::roles::OWNER.to_string()].into()
    } else {
        Default::default()
    };

    let not_saved = |why: String| GatewayMsg::Output {
        client_id,
        text: format!("Your character could not be saved ({why}). Nothing was created; try again in a moment.\nPick a name: "),
    };
    if let Err(e) = write_character(Path::new(CHARS_DIR), &CharacterFile {
        id:            char_id.clone(),
        account_id:    account_id.clone(),
        name:          input.clone(),
        home_location: None,
        roles,
        permissions: vec![],
        faction:       Faction::default(),
        profession:    profession.as_ref().map(|p| p.id.clone()),
        appearance:    Some(draft.appearance.clone()),
    }) {
        eprintln!("Could not write character '{char_id}': {e}");
        send(writer, not_saved(e.to_string())).await;
        return Some(SessionState::NeedCharName { account_id, draft: Some(Box::new(draft)) });
    }

    let listed = match load_account(Path::new(ACCOUNTS_DIR), &account_id) {
        Ok(Some(mut account)) => {
            account.characters.push(CharacterRef { id: char_id.clone(), name: input.clone() });
            write_account(Path::new(ACCOUNTS_DIR), &account).map_err(|e| e.to_string())
        }
        Ok(None) => Err("the account is missing".to_string()),
        Err(e)   => Err(e.to_string()),
    };
    if let Err(why) = listed {
        eprintln!("Could not add '{char_id}' to account '{account_id}': {why}");
        // Without the account listing the character could never be reached again.
        if let Err(e) = std::fs::remove_file(Path::new(CHARS_DIR).join(format!("{char_id}.json"))) {
            eprintln!("Could not remove the unlisted character file for '{char_id}': {e}");
        }
        send(writer, not_saved(why)).await;
        return Some(SessionState::NeedCharName { account_id, draft: Some(Box::new(draft)) });
    }

    let recorded = if is_owner { rustmud::roles::record_owner(owner_file, &account_id) } else { Ok(()) };
    if let Err(e) = recorded {
        eprintln!("Could not record the server's owner: {e}");
    }

    match retire_player_files(Path::new(PLAYERS_DIR), &char_id) {
        Ok(moved) => for p in moved {
            eprintln!("Moved leftover player file for new character '{char_id}' to {}", p.display());
        },
        Err(e) => eprintln!("Could not move leftover player files for '{char_id}': {e}"),
    }
    let leftover = purge_bound(&char_id, state);
    if leftover > 0 {
        eprintln!("Destroyed {leftover} leftover item(s) bound to an earlier '{char_id}'");
    }

    let welcome_suffix = if is_owner {
        " (You are the owner of this server.)"
    } else {
        ""
    };
    let arrival = profession.as_ref().map_or(String::new(), |p| format!("{{y}}{}{{/}}\n", p.arrival_note));
    send(writer, GatewayMsg::Output {
        client_id,
        text: format!(
            "Welcome to RustMud, {input}!{welcome_suffix} Type 'help' for commands.\n\n{arrival}\
             The pod's display blinks: your belongings are waiting in your locker in Cargo Bay 3, east of here.\n\n"
        ),
    }).await;

    match restore_character(client_id, &char_id, state, sessions, writer, true).await {
        Ok(s) => {
            report_login(client_id, &account_id, state);
            state.outfit_new_character(client_id, &draft);
            if let Some(sheet) = &draft.stats {
                state.start_stats(client_id, &sheet.bought);
            }
            give_description(client_id, &draft, state);
            if draft.facts.is_some() && !state.ai.has_use(rustmud::describe::USE) {
                send(writer, GatewayMsg::Output { client_id, text: "Descriptions can't be written from your \
                    facts right now, so you have a plain one for the moment. Your facts are kept and used \
                    when they can be.\n\n".to_string() }).await;
            }
            save_player(client_id, &char_id, state);
            send(writer, GatewayMsg::Authenticated { client_id, character_id: char_id }).await;
            Some(s)
        }
        Err(msg) => {
            send(writer, GatewayMsg::Output { client_id, text: msg }).await;
            send(writer, GatewayMsg::Disconnect { client_id }).await;
            None
        }
    }
}

pub(super) fn char_select_screen(account: &AccountFile, state: &GameState) -> String {
    let mut out = format!("\nWelcome, {}!\n\n-- Characters --\n", account.username);
    if account.characters.is_empty() {
        out.push_str("  (no characters yet)\n");
    } else {
        for (i, cr) in account.characters.iter().enumerate() {
            let location_name = match load_player_with_fallback(Path::new(PLAYERS_DIR), &cr.id) {
                Ok(PlayerLoad::Loaded(cs)) | Ok(PlayerLoad::FromBackup { save: cs, .. }) =>
                    location_display_name(cs.location, &state.world),
                Ok(PlayerLoad::New) => "The Beginning".to_string(),
                Err(_)              => "(record unreadable)".to_string(),
            };
            out.push_str(&format!("  {}. {} — {}\n", i + 1, cr.name, location_name));
        }
    }
    out.push_str("\n  N. New character\n");
    if !account.characters.is_empty() {
        out.push_str("  D. Delete a character\n");
    }
    out.push_str("\nChoose: ");
    out
}

fn location_display_name(loc: PlayerLocation, world: &World) -> String {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "The Beginning".to_string())
        }
        PlayerLocation::Room { room_id } => {
            world.get_room(room_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "The Beginning".to_string())
        }
    }
}

fn is_valid_char_name(s: &str) -> bool {
    (3..=24).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphabetic()) && !s.eq_ignore_ascii_case("quit")
}

/// The draft a name applies to: a new one, or the kept draft of a player
/// whose first choice of name was taken, which goes straight back to its summary.
fn named_draft(draft: Option<Box<Draft>>, name: String) -> Box<Draft> {
    match draft {
        Some(mut d) => {
            d.rename(name);
            d
        }
        None => Box::new(Draft::new(name)),
    }
}

/// Only a player choosing to enter the game is a login. A game restart
/// re-attaches players who never left, and a takeover moves a live session.
fn report_login(client_id: u32, account_id: &str, state: &mut GameState) {
    let Some((place, player_name)) = state.players.get(&client_id).map(|p| (p.core.location, p.core.name.clone())) else {
        return;
    };
    let ip = state.client_ips.get(&client_id).map_or_else(|| "unknown".to_string(), |a| a.to_string());
    let alert = format!("{{Y}}[EVENT]{{/}} Login: {{C}}{player_name}{{/}} (account: {account_id}, ip: {ip})\n");
    state.alert_events(client_id, &alert);
    let login = rustmud::events::Event::player(rustmud::events::EventKind::Login, client_id, place);
    rustmud::events::happened(state, [login]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rustmud::creation::Step;

    fn account_with(names: &[&str]) -> AccountFile {
        let mut a: AccountFile = serde_json::from_str(r#"{"username":"a","password_hash":"x"}"#).unwrap();
        a.characters = names.iter().map(|n| CharacterRef { id: n.to_lowercase(), name: n.to_string() }).collect();
        a
    }

    /// A draft at the Description step with `facts` given, AI on.
    fn describing(state: &GameState) -> Box<Draft> {
        let mut d = Box::new(Draft::new("Ann"));
        d.enable_ai_description();
        for input in ["done", "1", "suggested", "done", "1 2 3 4 5"] {
            d.input(input, &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        while d.step != Step::Facts {
            d.input("skip", &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        d.input("wiry", &state.creation, &state.stats_cfg, &state.world.object_registry);
        assert_eq!(d.step, Step::Description);
        d
    }

    fn game_state() -> GameState {
        let mut state = state_with_player();
        state.creation = rustmud::creation::CreationConfig::load(Path::new(CREATION_CONFIG)).unwrap();
        state.stats_cfg = rustmud::stats::StatsConfig::load(Path::new(STATS_CONFIG)).unwrap();
        state.world.object_registry = rustmud::world::loader::load_world(Path::new("data")).unwrap().object_registry;
        state
    }

    fn reply(client_id: u32, key: &str, request: u64, result: Result<&str, &str>) -> rustmud::ai::AiReply {
        rustmud::ai::AiReply {
            client_id, character_id: key.into(), purpose: rustmud::ai::Purpose::CreationDescription { request },
            result: result.map(Into::into).map_err(Into::into),
        }
    }

    #[test]
    fn a_creation_description_is_queued_and_its_reply_reaches_only_that_draft() {
        let mut state = game_state();
        let mut draft = describing(&state);
        assert_eq!(send_creation_description(7, "acct", &mut draft, &mut state, 0), None);
        assert_eq!(state.ai_queue.len(), 1);
        assert!(state.ai_queue[0].user.contains("<facts>\nwiry"));
        let key = state.ai_queue[0].character_id.clone();
        let rustmud::ai::Purpose::CreationDescription { request } = state.ai_queue[0].purpose else { panic!() };
        let mut sessions = HashMap::from([(7, SessionState::Creating { account_id: "acct".into(), draft })]);
        let theirs = reply(7, "creation:other:ann", request, Ok("Theirs."));
        assert_eq!(apply_creation_reply(theirs, request, &mut state, &mut sessions, 0), None,
                   "another account's reply on a reused connection number");
        assert_eq!(apply_creation_reply(reply(8, &key, request, Ok("A.")), request, &mut state, &mut sessions, 0), None,
                   "no such session");
        let ours = reply(7, &key, request, Ok("A wiry figure."));
        assert_eq!(creation_request(&ours), Some(request), "routed to the creation session");
        let shown = apply_creation_reply(ours, request, &mut state, &mut sessions, 0).unwrap();
        assert!(shown.contains("A wiry figure."), "{shown}");
        let in_game = rustmud::ai::AiReply { client_id: 7, character_id: "ann".into(),
            purpose: rustmud::ai::Purpose::ProposedDescription, result: Ok("x".into()) };
        assert_eq!(creation_request(&in_game), None, "in-game replies go to describe::on_reply");
    }

    #[test]
    fn only_one_creation_description_is_out_at_a_time() {
        let mut state = game_state();
        let mut draft = describing(&state);
        assert_eq!(send_creation_description(7, "acct", &mut draft, &mut state, 0), None);
        let key = state.ai_queue[0].character_id.clone();
        let rustmud::ai::Purpose::CreationDescription { request: first } = state.ai_queue[0].purpose else { panic!() };
        state.ai_queue.clear();
        for line in ["back", "tall and wiry"] {
            draft.input(line, &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        assert_eq!(send_creation_description(7, "acct", &mut draft, &mut state, 0), None);
        assert!(state.ai_queue.is_empty(), "the new request waits for the first to come back");
        let mut sessions = HashMap::from([(7, SessionState::Creating { account_id: "acct".into(), draft })]);
        assert_eq!(apply_creation_reply(reply(7, &key, first, Ok("Old.")), first, &mut state, &mut sessions, 0), None,
                   "the first answer is stale");
        assert_eq!(state.ai_queue.len(), 1, "and the waiting one goes out");
        assert!(state.ai_queue[0].user.contains("tall and wiry"), "{}", state.ai_queue[0].user);
    }

    #[test]
    fn nothing_goes_out_after_the_player_moves_on() {
        let mut state = game_state();
        let mut draft = describing(&state);
        send_creation_description(7, "acct", &mut draft, &mut state, 0);
        let key = state.ai_queue[0].character_id.clone();
        let rustmud::ai::Purpose::CreationDescription { request: first } = state.ai_queue[0].purpose else { panic!() };
        state.ai_queue.clear();
        for line in ["back", "tall and wiry", "skip"] {
            draft.input(line, &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        send_creation_description(7, "acct", &mut draft, &mut state, 0);
        let mut sessions = HashMap::from([(7, SessionState::Creating { account_id: "acct".into(), draft })]);
        apply_creation_reply(reply(7, &key, first, Ok("Old.")), first, &mut state, &mut sessions, 0);
        assert!(state.ai_queue.is_empty(), "the skipped request is never sent");
        assert!(state.describe_times.get("account:acct").is_none_or(|t| t.len() == 1), "nor counted");
    }

    #[test]
    fn a_reply_frees_a_draft_waiting_for_a_new_name() {
        let mut state = game_state();
        let mut draft = describing(&state);
        send_creation_description(7, "acct", &mut draft, &mut state, 0);
        let rustmud::ai::Purpose::CreationDescription { request } = state.ai_queue[0].purpose else { panic!() };
        state.ai_queue.clear();
        draft.input("skip", &state.creation, &state.stats_cfg, &state.world.object_registry);
        let mut sessions = HashMap::from([(7, SessionState::NeedCharName { account_id: "acct".into(),
                                                                            draft: Some(draft) })]);
        apply_creation_reply(reply(7, "creation:acct:other", request, Ok("Old.")), request, &mut state, &mut sessions, 0);
        let Some(SessionState::NeedCharName { draft: Some(mut draft), .. }) = sessions.remove(&7) else { panic!() };
        for line in ["back", "retry"] {
            draft.input(line, &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        assert!(draft.take_description_request().is_some(), "not stuck behind the old request");
    }

    #[test]
    fn the_account_limit_refuses_a_creation_description_with_a_note() {
        let mut state = game_state();
        for _ in 0..rustmud::describe::RATE_MAX {
            rustmud::describe::creation_limit(&mut state, "acct", 0);
        }
        let mut draft = describing(&state);
        let shown = send_creation_description(7, "acct", &mut draft, &mut state, 0).unwrap();
        assert!(shown.contains("descriptions written an hour") && shown.contains("skip"), "{shown}");
        assert!(state.ai_queue.is_empty());
    }

    #[test]
    fn a_new_character_arrives_with_the_accepted_description_or_their_facts() {
        let mut state = game_state();
        let mut draft = describing(&state);
        let request = draft.take_description_request().unwrap();
        draft.description_reply(request, Ok("A wiry figure.".into()));
        draft.input("accept", &state.creation, &state.stats_cfg, &state.world.object_registry);
        give_description(1, &draft, &mut state);
        assert_eq!(state.players[&1].description.as_deref(), Some("A wiry figure."));
        assert!(state.ai_queue.is_empty(), "no further call");

        let mut state = game_state();
        let mut draft = describing(&state);
        draft.input("skip", &state.creation, &state.stats_cfg, &state.world.object_registry);
        give_description(1, &draft, &mut state);
        assert_eq!(state.players[&1].description_facts.as_deref(), Some("wiry"));
    }

    #[test]
    fn delete_picks_the_character_by_its_list_number() {
        let account = account_with(&["Ann", "Bo"]);
        assert_eq!(character_by_number(&account, " 2 ").map(|c| c.id.as_str()), Some("bo"));
        for bad in ["0", "3", "", "x", "-1"] {
            assert!(character_by_number(&account, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn delete_is_offered_only_when_there_is_a_character() {
        let state = state_with_player();
        assert!(char_select_screen(&account_with(&["Ann"]), &state).contains("D. Delete a character"));
        assert!(!char_select_screen(&account_with(&[]), &state).contains("Delete"));
    }

    #[test]
    fn quit_is_not_a_name() {
        assert!(!is_valid_username("Quit") && !is_valid_char_name("QUIT"));
        assert!(is_valid_username("quitter") && is_valid_char_name("Quinn"));
    }

    #[test]
    fn names_are_ascii_so_lookalikes_cannot_pass() {
        assert!(is_valid_char_name("Ash") && is_valid_username("ash42"));
        assert!(!is_valid_char_name("\u{0410}sh"), "Cyrillic A");
        assert!(!is_valid_username("\u{0430}sh42"), "Cyrillic a");
        assert!(!is_valid_char_name("Zoë") && !is_valid_username("café99"));
    }

    #[test]
    fn a_kept_draft_takes_the_new_name_and_keeps_its_choices() {
        let mut kept = Draft::new("Ava");
        kept.profession = Some(2);
        kept.step = Step::Confirm;
        let d = named_draft(Some(Box::new(kept)), "Avah".into());
        assert_eq!((d.name.as_str(), d.profession, &d.step), ("Avah", Some(2), &Step::Confirm));
        let fresh = named_draft(None, "Bo".into());
        assert_eq!((fresh.name.as_str(), fresh.profession, &fresh.step), ("Bo", None, &Step::Appearance));
    }

    fn cora() -> CharacterRef {
        CharacterRef { id: "c".into(), name: "Åsa".into() }
    }

    #[test]
    fn a_delete_needs_the_exact_name() {
        let state = state_with_player();
        assert_eq!(delete_refusal("Asa", &cora(), &state).as_deref(), Some("Not deleted.\n"));
        assert_eq!(delete_refusal(" åSA ", &cora(), &state), None, "case is ignored, letters beyond ASCII too");
    }

    #[test]
    fn a_character_logged_in_elsewhere_is_not_deleted() {
        let mut state = state_with_player();
        state.add_player(2, "c", "Åsa", PlayerLocation::area(HexCoord::new(0, 0), 1));
        let note = delete_refusal("Åsa", &cora(), &state).unwrap();
        assert!(note.contains("Åsa is logged in on another connection"), "{note}");
    }

    #[test]
    fn a_login_is_seen_by_those_nearby() {
        let mut state = state_with_player();
        state.add_player(2, "q", "Q", PlayerLocation::area(HexCoord::new(0, 0), 1));
        report_login(2, "bob_acct", &mut state);
        assert_eq!(state.take_outbox(), vec![(1, "Q arrives.\n".to_string())]);
    }

    #[test]
    fn a_login_alerts_holders_of_the_events_permission() {
        let mut state = state_with_player();
        state.add_player(2, "q", "Q", PlayerLocation::room(99));
        state.add_player(3, "ev", "Ev", PlayerLocation::room(99));
        state.players.get_mut(&3).unwrap().roles = ["dev".to_string()].into();
        state.client_ips.insert(2, "203.0.113.42".parse().unwrap());
        report_login(2, "bob_acct", &mut state);
        let out = state.take_outbox();
        assert!(out.iter().all(|(c, _)| *c != 1 && *c != 2), "plain player and self do not get alert: {out:?}");
        let alert = out.iter().find(|(c, _)| *c == 3).map(|(_, t)| t.as_str()).expect("events holder gets alert");
        assert!(alert.contains("[EVENT]") && alert.contains("Q") && alert.contains("bob_acct")
            && alert.contains("203.0.113.42"), "{alert}");
    }
}
