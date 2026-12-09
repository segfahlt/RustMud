use super::*;

// Room 1 is the Cryo-Bay aboard the Perihelion — the new player start.
pub(super) fn start_loc() -> PlayerLocation {
    PlayerLocation::room(1)
}

pub(super) async fn restore_character(
    client_id:    u32,
    character_id: &str,
    state:        &mut GameState,
    sessions:     &mut HashMap<u32, SessionState>,
    writer:       &mut tokio::net::unix::OwnedWriteHalf,
    is_new:       bool,
) -> Result<SessionState, String> {
    let char_file    = load_character(Path::new(CHARS_DIR), character_id);
    let fallback_name = {
        let mut c = character_id.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
    };
    let display_name = char_file.as_ref().map_or(fallback_name.as_str(), |f| f.name.as_str());
    let account_id   = char_file.as_ref().map(|f| f.account_id.clone()).unwrap_or_default();
    let permissions  = char_file.as_ref()
        .map(|f| f.permissions.clone())
        .unwrap_or_else(|| [Permission::Player].into());

    // Already online on another connection: take that session over. Loading a
    // second copy from disk would let the two copies duplicate items.
    let online_elsewhere = if is_new {
        None
    } else {
        state.client_for_character(character_id).filter(|&old| old != client_id)
    };
    if let Some(old) = online_elsewhere {
        if !state.transfer_player(old, client_id) {
            eprintln!("Could not take over {character_id} from client {old} for client {client_id}");
            return Err("That character is already online and could not be taken over. Try again shortly.\n".to_string());
        }
        sessions.remove(&old);
        if let Some(p) = state.players.get_mut(&client_id) {
            p.is_admin = has_perm(&permissions, Permission::Admin);
            p.faction  = char_file.as_ref().map(|f| f.faction).unwrap_or_default();
        }
        send(writer, GatewayMsg::Output {
            client_id: old,
            text: "\nYour character has been logged in from another connection. Goodbye.\n".to_string(),
        }).await;
        send(writer, GatewayMsg::Disconnect { client_id: old }).await;
        eprintln!("Character {character_id} taken over by client {client_id} from client {old}");
        let loc_desc = describe_location(client_id, state);
        let text = format!(
            "Reconnected, {display_name}. Your other connection has been closed.\n\n{loc_desc}\n{{c}}>{{/}} "
        );
        send(writer, GatewayMsg::Output { client_id, text }).await;
        return Ok(SessionState::Playing { account_id, character_id: character_id.to_string(), permissions });
    }

    // A new character never inherits a player file left over from a deleted
    // character of the same name. For existing characters, refuse rather than
    // start fresh when nothing is readable: playing on would overwrite the record.
    let mut restore_note = String::new();
    let player_save = if is_new {
        None
    } else {
        match load_player_with_fallback(Path::new(PLAYERS_DIR), character_id) {
            Ok(PlayerLoad::New)        => None,
            Ok(PlayerLoad::Loaded(cs)) => Some(cs),
            Ok(PlayerLoad::FromBackup { save: cs, main_error }) => {
                match main_error {
                    Some(e) => {
                        eprintln!("Player record for {character_id} is damaged ({e}); restored from backup.");
                        match quarantine_player_save(Path::new(PLAYERS_DIR), character_id) {
                            Ok(dest) => eprintln!("Damaged record moved to {}", dest.display()),
                            Err(qe)  => eprintln!("Could not move damaged record aside: {qe}"),
                        }
                    }
                    None => eprintln!("Player record for {character_id} is missing; restored from backup."),
                }
                restore_note = "{Y}Your character record was damaged and has been restored \
                                from the most recent backup. Some recent progress may be lost.{/}\n\n"
                    .to_string();
                Some(cs)
            }
            Err(e) => {
                eprintln!("Could not load player record for {character_id} or its backup: {e}");
                return Err("Your character record could not be loaded. Please contact an admin.\n".to_string());
            }
        }
    };

    let location = match &player_save {
        Some(cs) if location_exists(cs.location, &state.world) => cs.location,
        _ => start_loc(),
    };

    state.more.remove(&client_id);
    state.add_player(client_id, character_id, display_name, location);

    if let Some(cs) = &player_save {
        state.restore_saved(client_id, cs);
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.is_admin        = has_perm(&permissions, Permission::Admin);
        p.faction         = char_file.as_ref().map(|f| f.faction).unwrap_or_default();
        p.profession      = char_file.as_ref().and_then(|f| f.profession.clone());
        p.appearance      = char_file.as_ref().and_then(|f| f.appearance.clone());
    }
    // Skills first: Conditioning adds to the maximum health and stamina the stats set.
    let skills_note = if state.restore_skills(client_id, player_save.as_ref()) {
        "{Y}Your profession's starting skills have been added. Type 'skills' to see them.{/}\n\n"
    } else {
        ""
    };
    state.restore_stats(client_id, player_save.as_ref());
    if !is_new {
        rustmud::describe::ensure_description(state, client_id);
    }

    let loc_desc = describe_location(client_id, state);
    let text = if is_new {
        format!("{loc_desc}\n{{c}}>{{/}} ")
    } else {
        format!("{restore_note}{}{skills_note}Welcome back, {display_name}!\n\n{loc_desc}\n{{c}}>{{/}} ",
            state.stats_login_note(client_id))
    };
    send(writer, GatewayMsg::Output { client_id, text }).await;

    Ok(SessionState::Playing { account_id, character_id: character_id.to_string(), permissions })
}

fn location_exists(loc: PlayerLocation, world: &World) -> bool {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).is_some()
        }
        PlayerLocation::Room { room_id } => world.get_room(room_id).is_some(),
    }
}
