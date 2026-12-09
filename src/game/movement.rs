use super::*;

/// Area mode (outdoor): all horizontal directions valid; Up/Down are vertical and don't apply.
/// Room mode: all 10 directions.
pub(super) fn is_valid_direction(dir: Direction, in_area: bool) -> bool {
    if !in_area {
        return true;
    }
    !matches!(dir, Direction::Up | Direction::Down)
}

/// Refuses a move, and tells a GMCP mapper so it does not draw a step that never happened.
fn wrong_way(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    state.gmcp_out.push((client_id, "Room.WrongDir".to_string(), format!("\"{dir}\"")));
    "You can't go that way.\n".to_string()
}

/// Moves a player through the event path: `Leave` may be refused, then the
/// move happens and `Leave` and `Arrive` are reported. `last_area`, when
/// given, replaces the area a building exit returns to, before any listener
/// runs. Err holds the refusal to show.
fn relocate(client_id: u32, to: PlayerLocation, route: Route, last_area: Option<Option<PlayerLocation>>,
            state: &mut GameState) -> Result<(), String> {
    use crate::events::{Event, EventKind};
    let Some(from) = state.players.get(&client_id).map(|p| p.core.location) else { return Err(String::new()) };
    if from == to {
        if let (Some(last), Some(p)) = (last_area, state.players.get_mut(&client_id)) {
            p.last_area = last;
        }
        return Ok(());
    }
    let leave = Event::player(EventKind::Leave, client_id, from).by(route);
    // A teleport is an admin's way out of anywhere, so nothing may refuse it.
    if route != Route::Unseen {
        crate::events::allow(state, &leave)?;
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.core.location = to;
        if let Some(last) = last_area {
            p.last_area = last;
        }
    }
    let came = match route {
        Route::Exit(d) => Route::Exit(d.opposite()),
        other          => other,
    };
    crate::events::happened(state, [leave, Event::player(EventKind::Arrive, client_id, to).by(came)]);
    Ok(())
}

/// A refused step: the refusal for the player, and `Room.WrongDir` so a
/// client's mapper knows the step was not taken.
fn refused_step(dir: Direction, refusal: String, client_id: u32, state: &mut GameState) -> String {
    state.gmcp_out.push((client_id, "Room.WrongDir".to_string(), format!("\"{dir}\"")));
    refusal
}

pub(super) fn go_direction(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            if !is_valid_direction(dir, true) {
                return wrong_way(dir, client_id, state);
            }
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };

            // Area exit takes priority.
            let area_exit = state.world
                .get_area(area_ref)
                .and_then(|area| area.exits.get(&dir).copied());
            if let Some(new_ref) = area_exit {
                let to = PlayerLocation::area(new_ref.zone, new_ref.area_id);
                if let Err(refused) = relocate(client_id, to, Route::Exit(dir), None, state) {
                    return refused_step(dir, refused, client_id, state);
                }
                state.arrive_in_area(new_ref);
                return describe_location(client_id, state);
            }

            // No area exit — auto-enter a gateway fixture that accepts this direction.
            let gateway_room = state.world.find_gateway(area_ref, dir);
            if let Some(room_id) = gateway_room {
                if let Err(refused) = relocate(client_id, PlayerLocation::room(room_id), Route::Inside, Some(Some(loc)), state) {
                    return refused_step(dir, refused, client_id, state);
                }
                return describe_location(client_id, state);
            }

            wrong_way(dir, client_id, state)
        }
        PlayerLocation::Room { room_id } => {
            let dest = state.world
                .get_room(room_id)
                .and_then(|room| room.exits.get(&dir).cloned());
            match dest {
                Some(ExitDestination::Room { room_id: new_id }) => {
                    if let Err(refused) = relocate(client_id, PlayerLocation::room(new_id), Route::Exit(dir), None, state) {
                        return refused_step(dir, refused, client_id, state);
                    }
                    describe_location(client_id, state)
                }
                Some(ExitDestination::Fixture(fixture_ref)) => {
                    // The exit names the gateway it leads through, so its area is where the
                    // player steps out, even if they came in through a different gate.
                    let area_ref = AreaRef { zone: fixture_ref.zone, area_id: fixture_ref.area_id };
                    let to = PlayerLocation::area(area_ref.zone, area_ref.area_id);
                    if let Err(refused) = relocate(client_id, to, Route::Outside, Some(None), state) {
                        return refused_step(dir, refused, client_id, state);
                    }
                    state.arrive_in_area(area_ref);
                    describe_location(client_id, state)
                }
                None => wrong_way(dir, client_id, state),
            }
        }
    }
}

pub(super) fn enter_fixture(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let area_ref = match loc.as_area_ref() {
        Some(r) => r,
        None    => return "You are already inside.\n".to_string(),
    };

    if !is_valid_direction(dir, true) {
        return "You can't go that way.\n".to_string();
    }

    // Find a gateway fixture matching this direction.
    let gateway_room = state.world.find_gateway(area_ref, dir);

    match gateway_room {
        Some(room_id) => {
            if let Err(refused) = relocate(client_id, PlayerLocation::room(room_id), Route::Inside, Some(Some(loc)), state) {
                return refused_step(dir, refused, client_id, state);
            }
            describe_location(client_id, state)
        }
        None => "There's nothing to enter here.\n".to_string(),
    }
}

/// `teleport <player>`: to where an online player is.
pub fn goto_player(name: &str, client_id: u32, state: &mut GameState) -> String {
    let Some(target) = state.find_player_by_name(name) else {
        return format!("'{}' is not online.\n", escape_player_text(&capitalize(name)));
    };
    if target == client_id {
        return "That's you.\n".to_string();
    }
    let loc = state.players[&target].core.location;
    if state.players.get(&client_id).is_some_and(|p| p.core.location == loc) {
        return format!("You are already where {} is.\n", state.players[&target].core.name);
    }
    teleport(loc, client_id, state)
}

pub fn teleport(loc: PlayerLocation, client_id: u32, state: &mut GameState) -> String {
    let exists = match loc {
        PlayerLocation::Room { room_id } =>
            state.world.get_room(room_id).is_some(),
        PlayerLocation::Area { zone_q, zone_r, area_id } =>
            state.world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).is_some(),
    };
    if !exists {
        return match loc {
            PlayerLocation::Room { room_id } =>
                format!("No room with id {}.\n", room_id),
            PlayerLocation::Area { zone_q, zone_r, area_id } =>
                format!("No area at ({},{}) id={}.\n", zone_q, zone_r, area_id),
        };
    }
    // A building exit falls back to its own area; a remembered area from
    // before the teleport would send the player somewhere unrelated.
    let _ = relocate(client_id, loc, Route::Unseen, Some(None), state);
    describe_location(client_id, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::{AreaRef, HexCoord};
    
    
    
    
    

    #[test]
    fn goto_a_player() {
        let mut state = make_state();
        state.add_player(2, "ash", "Ash", PlayerLocation::room(ROOM_ID));
        let out = goto_player("ash", CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID), "{out}");
        assert_eq!(goto_player("nobody", CLIENT, &mut state), "'Nobody' is not online.\n");
        assert_eq!(goto_player("tester", CLIENT, &mut state), "That's you.\n");
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        assert_eq!(goto_player("ash", CLIENT, &mut state), "You are already where Ash is.\n");
        assert!(state.players[&CLIENT].last_area.is_some(), "nothing moved, nothing forgotten");
    }

    #[test]
    fn go_north_moves_player() {
        let mut state = make_state();
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
        let (_, cont) = execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert!(cont);
        let expected = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(state.players[&CLIENT].core.location, expected);
    }

    #[test]
    fn go_blocked_keeps_location() {
        let mut state = make_state();
        execute(Command::Go(Direction::East), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn go_and_back_returns_to_start() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    // --- direction restriction in area mode ---

    #[test]
    fn area_mode_east_fails_without_exit() {
        // East is a valid area direction but area 1 has no east exit — should still fail gracefully.
        let mut state = make_state();
        let (out, _) = execute(Command::Go(Direction::East), CLIENT, &mut state);
        assert!(out.contains("can't go"), "expected can't go, got: {out}");
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn area_mode_rejects_up() {
        let mut state = make_state();
        let (out, _) = execute(Command::Go(Direction::Up), CLIENT, &mut state);
        assert!(out.contains("can't go"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    // --- auto-enter fixture when no area exit in that direction ---

    #[test]
    fn go_auto_enters_fixture_when_no_area_exit() {
        let mut state = make_state();
        // Move to area 2 (has gateway fixture, no north exit — only south back to area 1).
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        // go north again: no north area exit → falls through to auto-enter the gateway fixture.
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(
            state.players[&CLIENT].core.location,
            PlayerLocation::room(ROOM_ID),
        );
    }

    // --- enter_fixture ---

    #[test]
    fn enter_moves_player_into_room() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
    }

    #[test]
    fn enter_from_room_returns_already_inside() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let (out, _) = execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert!(out.contains("already inside"));
    }

    #[test]
    fn enter_with_no_fixture_returns_error() {
        let mut state = make_state();
        // Area 1 has no gateway fixture.
        let (out, _) = execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert!(out.contains("nothing to enter"));
    }

    // --- gateways and visits ---

    #[test]
    fn teleport_forgets_the_area_a_building_was_entered_from() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].last_area, None);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
    }

    #[test]
    fn leaving_a_building_ignores_a_remembered_area_that_no_longer_exists() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area =
            Some(PlayerLocation::area(HexCoord::new(7, 7), 9));
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
    }

    #[test]
    fn leaving_by_a_different_gate_steps_out_at_that_gate() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
        assert_eq!(state.players[&CLIENT].last_area, None);
    }

    #[test]
    fn validate_reports_area_gateway_reached_only_by_up_or_down() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("down".to_string());
        let errors = state.world.validate();
        assert!(errors.iter().any(|e| e.contains("'gate' uses 'down'")), "{errors:?}");
    }

    #[test]
    fn gateway_found_behind_other_objects() {
        let mut state = make_state();
        state.world.object_registry.insert("rubble".to_string(), plain_template("rubble", 0));
        let area2 = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        let objects = &mut state.world.get_area_mut(area2).unwrap().objects;
        objects.insert(0, ObjectInstance::new("rubble"));
        objects.insert(0, ObjectInstance::new("no_such_template"));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
    }

    #[test]
    fn gateway_with_misspelled_direction_matches_nothing() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("nrth".to_string());
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Go(Direction::West), CLIENT, &mut state);
        assert!(out.contains("can't go that way"), "got: {out}");
        assert!(state.world.validate().iter().any(|e| e.contains("unknown direction 'nrth'")));
    }

    #[test]
    fn walking_into_an_area_counts_a_visit() {
        let mut state = make_state();
        let area2 = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.world.get_area(area2).unwrap().evolution.visit_count, 1);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // into the room
        execute(Command::Go(Direction::South), CLIENT, &mut state); // out through the gate
        assert_eq!(state.world.get_area(area2).unwrap().evolution.visit_count, 2);
    }

    // --- last_area tracking ---

    #[test]
    fn last_area_set_on_auto_enter() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let area2_loc = PlayerLocation::area(HexCoord::new(0, 0), 2);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // no north exit → auto-enter
        assert_eq!(state.players[&CLIENT].last_area, Some(area2_loc));
    }

    #[test]
    fn exit_room_via_fixture_returns_to_last_area() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let area2_loc = PlayerLocation::area(HexCoord::new(0, 0), 2);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // no north exit → enter room
        execute(Command::Go(Direction::South), CLIENT, &mut state); // exit via fixture
        assert_eq!(state.players[&CLIENT].core.location, area2_loc);
        assert_eq!(state.players[&CLIENT].last_area, None); // consumed
    }

    // --- teleport ---

    #[test]
    fn teleport_to_valid_room() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
        assert!(!out.contains("No room"));
    }

    #[test]
    fn teleport_to_missing_room_returns_error() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::room(999), CLIENT, &mut state);
        assert!(out.contains("No room"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn teleport_to_valid_area() {
        let mut state = make_state();
        let dest = PlayerLocation::area(HexCoord::new(0, 0), 2);
        teleport(dest, CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, dest);
    }

    #[test]
    fn teleport_to_missing_area_returns_error() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::area(HexCoord::new(9, 9), 99), CLIENT, &mut state);
        assert!(out.contains("No area"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }
}
