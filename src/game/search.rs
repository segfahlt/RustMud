//! Hidden objects (the HIDDEN flag) and the `search` command that finds them.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::{location_objects, GameState};
use crate::roles::Perm;
use crate::world::{object::best_match, ObjectInstance, ObjectRegistry};

const PERCEPTION: &str = "perception";

impl GameState {
    /// Ids of the objects where this player stands that are hidden from them.
    /// Staff who see hidden things miss nothing.
    pub fn unseen_here(&self, client_id: u32) -> HashSet<String> {
        let Some(p) = self.players.get(&client_id) else { return HashSet::new() };
        if self.can(client_id, Perm::SeeHidden) {
            return HashSet::new();
        }
        let found = self.found.get(&p.character_id);
        location_objects(p.core.location, &self.world).iter()
            .filter(|o| self.world.object_registry.get(&o.template_id).is_some_and(|t| t.is_hidden()))
            .filter(|o| !found.is_some_and(|f| f.contains(&o.id)))
            .map(|o| o.id.clone())
            .collect()
    }

    /// Marks a hidden object where this player stands as found by them, so it
    /// shows for them. Objects that are not hidden need no record.
    pub fn mark_found(&mut self, client_id: u32, object_id: &str) {
        let Some(p) = self.players.get(&client_id) else { return };
        let hidden = location_objects(p.core.location, &self.world).iter()
            .find(|o| o.id == object_id)
            .and_then(|o| self.world.object_registry.get(&o.template_id))
            .is_some_and(|t| t.is_hidden());
        if hidden {
            self.found.entry(p.character_id.clone()).or_default().insert(object_id.to_string());
        }
    }

    /// Forgets an object everyone found: it left the floor (picked up or
    /// decayed), so wherever it lands next it is hidden again.
    pub fn forget_found(&mut self, object_id: &str) {
        self.found.retain(|_, ids| {
            ids.remove(object_id);
            !ids.is_empty()
        });
    }
}

/// `best_match` over the objects the player can see, as an index into `objects`.
pub(super) fn best_visible(objects: &[ObjectInstance], input: &str, registry: &ObjectRegistry,
                           unseen: &HashSet<String>) -> Option<usize> {
    let shown: Vec<usize> = (0..objects.len()).filter(|&i| !unseen.contains(&objects[i].id)).collect();
    best_match(shown.iter().map(|&i| &objects[i]), input, registry).map(|j| shown[j])
}

/// Searching reads the same, and trains the same, whether or not anything is
/// hidden, so neither the answer nor a skill gain gives a hiding place away.
/// One search per place per cooldown keeps retyping from beating the check.
pub(super) fn cmd_search(client_id: u32, state: &mut GameState) -> String {
    let nothing = "You search carefully but find nothing new.\n";
    let Some((loc, who)) = state.players.get(&client_id).map(|p| (p.core.location, p.character_id.clone())) else {
        return String::new();
    };
    let check = &state.skills_cfg.training.check;
    let (difficulty, cooldown) = (check.search, Duration::from_secs(check.search_cooldown_secs));
    let now = Instant::now();
    if state.searched.get(&who).is_some_and(|&(at, when)| at == loc && now.duration_since(when) < cooldown) {
        return "You have only just searched here. Give it a little while.\n".to_string();
    }
    state.searched.insert(who, (loc, now));

    let unseen = state.unseen_here(client_id);
    let (success, lines) = if unseen.is_empty() {
        (false, state.practise(client_id, PERCEPTION, difficulty))
    } else {
        let attempt = state.attempt(client_id, PERCEPTION, difficulty);
        (attempt.success, attempt.lines)
    };
    let mut out = String::new();
    if success {
        let registry = &state.world.object_registry;
        let mut finds: Vec<(String, String)> = location_objects(loc, &state.world).iter()
            .filter(|o| unseen.contains(&o.id))
            .map(|o| (o.id.clone(), o.short(registry).to_string()))
            .collect();
        finds.sort_by(|a, b| a.1.cmp(&b.1));
        for (id, short) in finds {
            state.mark_found(client_id, &id);
            out.push_str(&format!("You find {short}.\n"));
        }
    } else {
        out.push_str(nothing);
    }
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;
    use crate::game::execute;
    use crate::game::test_support::*;
    use crate::world::object::ObjectFlag;
    use crate::world::{AreaRef, HexCoord};

    fn with_hidden_scrap() -> GameState {
        let mut state = make_state_with_stackables();
        state.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        state.world.object_registry.get_mut("scrap").unwrap().flags.push(ObjectFlag::Hidden);
        state
    }

    fn start() -> AreaRef { AreaRef { zone: HexCoord::new(0, 0), area_id: 1 } }

    #[test]
    fn a_hidden_object_is_missing_until_found() {
        let mut state = with_hidden_scrap();
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(!out.contains("scrap"), "{out}");
        assert!(execute(Command::Get("scrap".into()), CLIENT, &mut state).0.contains("don't see"));
        assert!(!execute(Command::Examine("scrap".into()), CLIENT, &mut state).0.contains("Salvaged"));
        assert!(crate::gmcp::room_items(&state, CLIENT, start_loc()).iter().all(|i| !i.name.contains("scrap")));

        let id = state.world.get_area(start()).unwrap().objects.iter().find(|o| o.template_id == "scrap").unwrap().id.clone();
        state.mark_found(CLIENT, &id);
        assert!(execute(Command::Look(None), CLIENT, &mut state).0.contains("scrap"));
        assert!(crate::gmcp::room_items(&state, CLIENT, start_loc()).iter().any(|i| i.name.contains("scrap")));
        assert!(execute(Command::Get("scrap".into()), CLIENT, &mut state).0.starts_with("You pick up"));
    }

    #[test]
    fn found_is_per_character_and_staff_see_everything() {
        let mut state = with_hidden_scrap();
        state.add_player(2, "bob", "Bob", start_loc());
        let id = state.world.get_area(start()).unwrap().objects.iter().find(|o| o.template_id == "scrap").unwrap().id.clone();
        state.mark_found(CLIENT, &id);
        assert!(state.unseen_here(CLIENT).is_empty());
        assert!(state.unseen_here(2).contains(&id), "Bob has not found it");
        state.players.get_mut(&2).unwrap().roles = ["admin".to_string()].into();
        assert!(state.unseen_here(2).is_empty());
    }

    #[test]
    fn search_reveals_on_success_and_says_the_same_when_nothing_is_there() {
        let mut state = with_hidden_scrap();
        (state.skills_cfg.training.check.min, state.skills_cfg.training.check.max) = (0, 100);
        state.skills_cfg.training.check.search = -1000.0;
        let (out, _) = execute(Command::Search, CLIENT, &mut state);
        assert!(out.starts_with("You find scrap metal"), "{out}");
        assert!(state.unseen_here(CLIENT).is_empty());
        let (out, _) = execute(Command::Search, CLIENT, &mut state);
        assert_eq!(out, "You have only just searched here. Give it a little while.\n");
        state.skills_cfg.training.check.search_cooldown_secs = 0;
        let (out, _) = execute(Command::Search, CLIENT, &mut state);
        assert!(out.starts_with("You search carefully but find nothing new.\n"), "{out}");

        let mut state = with_hidden_scrap();
        (state.skills_cfg.training.check.min, state.skills_cfg.training.check.max) = (0, 100);
        state.skills_cfg.training.check.search = 1000.0;
        let (out, _) = execute(Command::Search, CLIENT, &mut state);
        assert!(out.starts_with("You search carefully but find nothing new.\n"), "a miss reads like an empty place: {out}");
        assert!(!state.unseen_here(CLIENT).is_empty());
    }

    #[test]
    fn a_concealed_item_held_by_someone_does_not_show_when_they_are_examined() {
        let mut state = with_hidden_scrap();
        state.add_player(2, "bob", "Bob", start_loc());
        *state.players.get_mut(&2).unwrap().equipment
            .slot_mut(crate::world::object::EquipSlot::MainHand) = Some(ObjectInstance::new("scrap"));
        let (out, _) = execute(Command::Examine("bob".into()), CLIENT, &mut state);
        assert!(!out.contains("scrap"), "{out}");
        let (out, _) = execute(Command::Examine("bob".into()), 2, &mut state);
        assert!(out.contains("scrap"), "Bob sees his own: {out}");
    }

    #[test]
    fn dropping_onto_an_unfound_hidden_stack_does_not_reveal_it() {
        let mut state = with_hidden_scrap();
        let floor_id = state.world.get_area(start()).unwrap().objects.iter()
            .find(|o| o.template_id == "scrap").unwrap().id.clone();
        state.world.get_area_mut(start()).unwrap().objects.iter_mut()
            .for_each(|o| if o.template_id == "scrap" { o.dropped_at = Some(0) });
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("scrap"));
        execute(Command::Drop("scrap".into()), CLIENT, &mut state);
        assert!(state.unseen_here(CLIENT).contains(&floor_id), "still hidden");
        assert_eq!(state.unseen_here(CLIENT).len(), 1, "the drop went into its own stack");
    }

    #[test]
    fn picking_up_or_decay_forgets_a_find() {
        let mut state = with_hidden_scrap();
        state.add_player(2, "bob", "Bob", start_loc());
        let id = state.world.get_area(start()).unwrap().objects.iter().find(|o| o.template_id == "scrap").unwrap().id.clone();
        state.mark_found(2, &id);
        state.mark_found(CLIENT, &id);
        execute(Command::Get("scrap".into()), CLIENT, &mut state);
        assert!(state.found.is_empty(), "{:?}", state.found);
        state.mark_found(CLIENT, "not-a-floor-object");
        assert!(state.found.is_empty(), "only hidden objects here are recorded");
    }

    #[test]
    fn dropping_a_hidden_item_leaves_it_found_for_the_dropper_only() {
        let mut state = with_hidden_scrap();
        state.add_player(2, "bob", "Bob", start_loc());
        state.world.get_area_mut(start()).unwrap().objects.retain(|o| o.template_id != "scrap");
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("scrap"));
        execute(Command::Drop("scrap".into()), CLIENT, &mut state);
        assert!(state.unseen_here(CLIENT).is_empty());
        assert_eq!(state.unseen_here(2).len(), 1);
    }
}
