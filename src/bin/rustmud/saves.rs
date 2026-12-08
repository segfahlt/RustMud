use super::*;

pub(super) fn do_save(
    state:    &GameState,
    sessions: &HashMap<u32, SessionState>,
    save:     &mut WorldSave,
    use_home: bool,
) {
    for (client_id, session) in sessions {
        if let SessionState::Playing { character_id, .. } = session {
            if use_home {
                if let Some(s) = state.snapshot_character_at_home(*client_id, home_loc_for(character_id)) {
                    write_player_save(Path::new(PLAYERS_DIR), character_id, &s)
                        .unwrap_or_else(|e| eprintln!("Save failed for {character_id}: {e}"));
                }
            } else {
                save_player(*client_id, character_id, state);
            }
        }
    }
    write_save(state, save);
}

pub(super) fn save_player(client_id: u32, character_id: &str, state: &GameState) {
    if let Some(s) = state.snapshot_character(client_id) {
        write_player_save(Path::new(PLAYERS_DIR), character_id, &s)
            .unwrap_or_else(|e| eprintln!("Save failed for {character_id}: {e}"));
    }
}

fn write_save(state: &GameState, save: &mut WorldSave) {
    state.capture_world(save);
    write_world_save(save, Path::new(SAVE_PATH))
        .unwrap_or_else(|e| eprintln!("Save failed: {e}"));
    flush_room_id_sequence(Path::new("data"), &state.world)
        .unwrap_or_else(|e| eprintln!("Room ID flush failed: {e}"));
}

fn home_loc_for(character_id: &str) -> PlayerLocation {
    load_character(Path::new(CHARS_DIR), character_id)
        .and_then(|c| c.home_location)
        .unwrap_or_else(start_loc)
}
