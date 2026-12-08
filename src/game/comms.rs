use super::*;

pub(super) fn cmd_say(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let heard = format!("{{y}}{name} says, \"{text}\"{{/}}\n");
    for id in state.others_at(client_id, loc) {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "say", &name, &heard);
    }
    let said = format!("{{y}}You say, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "say", &name, &said);
    said
}

pub(super) fn cmd_yell(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let heard = format!("{{Y}}{name} yells, \"{text}\"{{/}}\n");
    for target_loc in state.yell_locations(loc) {
        for id in state.others_at(client_id, target_loc) {
            state.push_outbox(id, heard.clone());
            state.chat_gmcp(id, "yell", &name, &heard);
        }
    }
    let said = format!("{{Y}}You yell, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "yell", &name, &said);
    said
}

pub(super) fn cmd_whisper(target: &str, text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let target = &escape_player_text(target);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("No one named '{target}' is here.\n");
    };
    if target_id == client_id {
        return "You can't whisper to yourself.\n".to_string();
    }
    let target_loc = state.players[&target_id].core.location;
    if target_loc != loc {
        return format!("No one named '{target}' is here.\n");
    }

    let target_name = state.players[&target_id].core.name.clone();
    let heard = format!("{{m}}{name} whispers, \"{text}\"{{/}}\n");
    state.push_outbox(target_id, heard.clone());
    state.chat_gmcp(target_id, "whisper", &name, &heard);
    let said = format!("{{m}}You whisper to {target_name}, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "whisper", &name, &said);
    said
}

pub(super) fn cmd_tell(target: &str, text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let target = &escape_player_text(target);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("'{target}' is not online.\n");
    };
    if target_id == client_id {
        return "You can't tell yourself anything you don't already know.\n".to_string();
    }

    let target_name = state.players[&target_id].core.name.clone();
    let heard = format!("{{m}}{name} tells you, \"{text}\"{{/}}\n");
    state.push_outbox(target_id, heard.clone());
    state.chat_gmcp(target_id, "tell", &name, &heard);
    let said = format!("{{m}}You tell {target_name}, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "tell", &name, &said);
    said
}

pub(super) fn cmd_gossip(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let heard = format!("{{c}}{name} gossips, \"{text}\"{{/}}\n");
    let targets: Vec<u32> = state.players.keys().copied().filter(|&id| id != client_id).collect();
    for id in targets {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "gossip", &name, &heard);
    }
    let said = format!("{{c}}You gossip, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "gossip", &name, &said);
    said
}

pub(super) fn cmd_ooc(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let heard = format!("{{K}}[OOC] {name}: {text}{{/}}\n");
    let targets: Vec<u32> = state.players.keys().copied().filter(|&id| id != client_id).collect();
    for id in targets {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "ooc", &name, &heard);
    }
    let said = format!("{{K}}[OOC] You: {text}{{/}}\n");
    state.chat_gmcp(client_id, "ooc", &name, &said);
    said
}

pub(super) fn cmd_faction_chat(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name    = actor.core.name.clone();
    let faction = actor.faction;

    let heard = format!("{{G}}[{}] {name}: {text}{{/}}\n", faction.label());
    for id in state.others_with_faction(client_id, faction) {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "faction", &name, &heard);
    }
    let said = format!("{{G}}[{}] You: {text}{{/}}\n", faction.label());
    state.chat_gmcp(client_id, "faction", &name, &said);
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::HexCoord;
    
    
    
    
    

    // --- communication ---

    #[test]
    fn say_reaches_other_player_in_same_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        let (out, _) = execute(Command::Say("hello".to_string()), CLIENT, &mut state);
        assert!(out.contains("You say"));
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{y}Tester says, \"hello\"{/}\n".to_string())]);
    }

    #[test]
    fn say_escapes_color_tags_and_control_chars_for_listeners() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Say("Hi {k}hidden{/} \x1b[5m".to_string()), CLIENT, &mut state);
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{y}Tester says, \"Hi {{k}hidden{{/} [5m\"{/}\n".to_string())]);
        let shown = crate::color::colorize(&outbox[0].1, false);
        assert_eq!(shown, "Tester says, \"Hi {k}hidden{/} [5m\"\n");
    }

    #[test]
    fn gossip_escapes_color_tags() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Gossip("{R}LOUD".to_string()), CLIENT, &mut state);
        let (_, msg) = &state.take_outbox()[0];
        assert!(msg.contains("{{R}LOUD"), "got: {msg}");
    }

    #[test]
    fn others_see_a_player_come_and_go() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.add_player(2, "tester3", "Tester3", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (2, "Tester leaves north.\n".to_string()),
            (1, "Tester arrives from the south.\n".to_string()),
        ], "the leave line first, then the arrival");
    }

    #[test]
    fn a_refused_move_leaves_the_player_where_they_were() {
        use crate::events::{Event, EventKind, Listener, Verdict};
        struct Guard;
        impl Listener for Guard {
            fn name(&self) -> &'static str { "guard" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Leave] }
            fn before(&self, _: &Event, _: &GameState) -> Verdict {
                Verdict::Refuse("A guard steps into your path.\n".into())
            }
        }
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.events.register(Box::new(Guard));
        let (out, _) = execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(out, "A guard steps into your path.\n");
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
        assert!(state.take_outbox().is_empty(), "nobody saw a move that did not happen");
        assert!(crate::events::log_report(&state, 1).contains("refused by guard"));
    }

    #[test]
    fn going_into_and_out_of_a_building_reads_as_inside_and_outside() {
        let mut state = make_state();
        let area2 = PlayerLocation::area(HexCoord::new(0, 0), 2);
        state.add_player(1, "watcher", "Watcher", area2);
        state.add_player(2, "inside", "Inside", PlayerLocation::room(ROOM_ID));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        state.take_outbox();
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (1, "Tester goes inside.\n".to_string()),
            (2, "Tester comes in from outside.\n".to_string()),
        ]);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (2, "Tester goes outside.\n".to_string()),
            (1, "Tester comes out from inside.\n".to_string()),
        ]);
    }

    #[test]
    fn arrive_listeners_see_the_area_a_building_returns_to() {
        use crate::events::{Actions, Event, EventKind, Listener};
        use std::cell::RefCell;
        use std::rc::Rc;
        struct Spy(Rc<RefCell<Vec<Option<PlayerLocation>>>>);
        impl Listener for Spy {
            fn name(&self) -> &'static str { "spy" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Arrive] }
            fn after(&self, _: &Event, state: &GameState, _: &mut Actions) {
                self.0.borrow_mut().push(state.players[&CLIENT].last_area);
            }
        }
        let mut state = make_state();
        let seen = Rc::new(RefCell::new(Vec::new()));
        state.events.register(Box::new(Spy(seen.clone())));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        let area2 = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(*seen.borrow(), vec![None, Some(area2)]);
    }

    #[test]
    fn a_refused_step_tells_the_mapper_it_was_not_taken() {
        use crate::events::{Event, EventKind, Listener, Verdict};
        struct Wall;
        impl Listener for Wall {
            fn name(&self) -> &'static str { "wall" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Leave] }
            fn before(&self, _: &Event, _: &GameState) -> Verdict { Verdict::Refuse("No.\n".into()) }
        }
        let mut state = make_state();
        state.events.register(Box::new(Wall));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.gmcp_out, vec![(CLIENT, "Room.WrongDir".to_string(), "\"north\"".to_string())]);
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID),
            "nothing refuses a teleport");
    }

    #[test]
    fn teleporting_to_where_you_stand_is_not_seen() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        teleport(start_loc(), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.players[&CLIENT].last_area, None);
    }

    #[test]
    fn a_teleport_is_seen_as_vanishing_and_appearing() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.add_player(2, "tester3", "Tester3", PlayerLocation::room(ROOM_ID));
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (1, "Tester is gone.\n".to_string()),
            (2, "Tester appears.\n".to_string()),
        ]);
    }

    #[test]
    fn leaving_the_game_is_seen_by_those_nearby() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.remove_player(CLIENT);
        assert_eq!(state.take_outbox(), vec![(1, "Tester leaves.\n".to_string())]);
        let log = crate::events::log_report(&state, 1);
        assert!(log.contains("Logout") && log.contains("done"), "{log}");
    }

    #[test]
    fn say_does_not_reach_other_locations() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Say("hello".to_string()), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn yell_reaches_adjacent_area() {
        let mut state = make_state();
        // Area 2 is connected north of the start area (area 1).
        state.add_player(1, "tester2", "Tester2", PlayerLocation::area(HexCoord::new(0, 0), 2));
        execute(Command::Yell("incoming!".to_string()), CLIENT, &mut state);
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{Y}Tester yells, \"incoming!\"{/}\n".to_string())]);
    }

    #[test]
    fn whisper_delivers_to_target_only() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        let (out, _) = execute(
            Command::Whisper { target: "tester2".to_string(), text: "psst".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("You whisper to Tester2"));
        assert_eq!(state.take_outbox(), vec![(1, "{m}Tester whispers, \"psst\"{/}\n".to_string())]);
    }

    #[test]
    fn whisper_fails_when_target_not_co_located() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        let (out, _) = execute(
            Command::Whisper { target: "tester2".to_string(), text: "psst".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("No one named"));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn tell_delivers_regardless_of_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        let (out, _) = execute(
            Command::Tell { target: "tester2".to_string(), text: "hey".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("You tell Tester2"));
        assert_eq!(state.take_outbox(), vec![(1, "{m}Tester tells you, \"hey\"{/}\n".to_string())]);
    }

    #[test]
    fn tell_unknown_player_fails() {
        let mut state = make_state();
        let (out, _) = execute(
            Command::Tell { target: "nobody".to_string(), text: "hey".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("not online"));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn gossip_reaches_everyone_online_regardless_of_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Gossip("hi all".to_string()), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![(1, "{c}Tester gossips, \"hi all\"{/}\n".to_string())]);
    }

    #[test]
    fn faction_chat_reaches_only_same_faction() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.players.get_mut(&1).unwrap().faction = crate::faction::Faction::Corporate;
        execute(Command::FactionChat("status?".to_string()), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty(), "different faction should not hear it");
    }

    #[test]
    fn faction_chat_reaches_same_faction_player() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        // Both default to Colonist.
        execute(Command::FactionChat("status?".to_string()), CLIENT, &mut state);
        assert_eq!(
            state.take_outbox(),
            vec![(1, "{G}[Colonist] Tester: status?{/}\n".to_string())]
        );
    }
}
