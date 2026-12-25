//! Hand-written NPCs, one file each in `data/npcs/`. See `design/npcs.md`.

use serde::{Deserialize, Serialize};

use crate::faction::Faction;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NpcTemplate {
    pub id:          String,
    /// What the NPC is called in speech: "Priya says, ..."
    pub name:        String,
    /// Keywords; any word of `short` also matches.
    #[serde(default)]
    pub names:       Vec<String>,
    pub short:       String,
    pub room_look:   String,
    pub description: String,
    pub home_room:   u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profession:  Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction:     Option<Faction>,
    pub greeting:    String,
    /// For a player met before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greeting_again: Option<String>,
    /// For a player not seen for `LONG_ABSENCE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greeting_long_absence: Option<String>,
    /// Said after every greeting, so a returning player is reminded what the
    /// NPC will talk about: "Ask me about the gates, work, or what's outside."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint:        Option<String>,
    /// Who they are, as they would tell a stranger; the answer to `ask <npc> self`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story:       Option<String>,
    #[serde(default)]
    pub topics:      Vec<Topic>,
    pub fallback:    String,
    /// Object ids the NPC wears and wields, put on when it is placed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equipment:   Vec<crate::mob::player::Gear>,
    /// Skills this NPC can teach for Insight (`learn <skill> from <npc>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teaches:     Option<crate::skills::Teaches>,
    /// Optional vendor shop run by this NPC (`list`, `buy`, `sell`, `value`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop:        Option<crate::world::Shop>,
    /// Unused until the AI layer: the NPC's voice and limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona:     Option<Persona>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    /// Matched against what the player says, the way names are matched
    /// against what they type: "gate" answers "the gates" and "south gate".
    pub keys:  Vec<String>,
    pub reply: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Persona {
    pub voice: String,
    #[serde(default)]
    pub knows: Vec<String>,
    #[serde(default)]
    pub never: Vec<String>,
}

impl NpcTemplate {
    /// How well a player's words name this NPC: 0 for a keyword, 1 for words
    /// of its short name, None for no match. Lower wins.
    pub fn match_rank(&self, input: &str) -> Option<u8> {
        if crate::names::keyword_matches(input, &self.names) {
            Some(0)
        } else if crate::names::words_match(input, &self.short) {
            Some(1)
        } else {
            None
        }
    }

    /// Problems a builder must fix; empty when the NPC is sound. Rooms are
    /// checked by the world.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let who = &self.id;
        if self.id.is_empty() || self.id.chars().any(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')) {
            out.push(format!("npc '{who}': id must be lowercase letters, digits and underscores"));
        }
        for (field, text) in [("name", &self.name), ("short", &self.short), ("room_look", &self.room_look),
                              ("description", &self.description), ("greeting", &self.greeting),
                              ("fallback", &self.fallback)] {
            if text.trim().is_empty() {
                out.push(format!("npc '{who}': {field} is empty"));
            }
        }
        for (field, text) in [("hint", &self.hint), ("story", &self.story)] {
            if text.as_ref().is_some_and(|t| t.trim().is_empty()) {
                out.push(format!("npc '{who}': {field} is empty; leave it out instead"));
            }
        }
        for (i, t) in self.topics.iter().enumerate() {
            if t.keys.is_empty() || t.keys.iter().any(|k| k.trim().is_empty()) {
                out.push(format!("npc '{who}': topic {} needs keys, none empty", i + 1));
            }
            if t.reply.trim().is_empty() {
                out.push(format!("npc '{who}': topic {} has no reply", i + 1));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json() -> serde_json::Value {
        serde_json::json!({
            "id": "priya", "name": "Priya", "names": ["priya", "guard"], "short": "Gate Guard Priya",
            "room_look": "Gate Guard Priya watches the road.", "description": "A tired woman.",
            "home_room": 10, "faction": "colonist", "greeting": "Hello.",
            "topics": [{ "keys": ["gate"], "reply": "It stays open." }],
            "fallback": "No idea.",
            "persona": { "voice": "Short sentences.", "knows": ["the gate"], "never": ["codes"] }
        })
    }

    #[test]
    fn a_sound_npc_loads_with_no_problems() {
        let npc: NpcTemplate = serde_json::from_value(json()).unwrap();
        assert!(npc.problems().is_empty(), "{:?}", npc.problems());
        assert_eq!(npc.faction, Some(Faction::Colonist));
        assert_eq!(npc.persona.unwrap().never, vec!["codes".to_string()]);
    }

    #[test]
    fn a_misspelt_field_is_refused() {
        let mut v = json();
        v["greting_again"] = serde_json::json!("Back.");
        let err = serde_json::from_value::<NpcTemplate>(v).unwrap_err().to_string();
        assert!(err.contains("greting_again"), "{err}");
    }

    #[test]
    fn problems_are_listed_for_the_builder() {
        let mut npc: NpcTemplate = serde_json::from_value(json()).unwrap();
        npc.id = "Priya Two".into();
        npc.fallback = " ".into();
        npc.topics.push(Topic { keys: vec![], reply: String::new() });
        let p = npc.problems();
        assert!(p.iter().any(|e| e.contains("lowercase")), "{p:?}");
        assert!(p.iter().any(|e| e.contains("fallback is empty")), "{p:?}");
        assert!(p.iter().any(|e| e.contains("topic 2 needs keys")), "{p:?}");
        assert!(p.iter().any(|e| e.contains("topic 2 has no reply")), "{p:?}");
    }

    #[test]
    fn the_world_refuses_an_npc_whose_room_or_gear_is_missing() {
        let mut world = crate::world::World::new();
        let mut npc: NpcTemplate = serde_json::from_value(json()).unwrap();
        npc.equipment = vec!["no_such_jacket".into()];
        world.npc_templates.insert(npc.id.clone(), npc);
        let errors = world.validate();
        assert!(errors.iter().any(|e| e.contains("npc 'priya': home_room 10 does not exist")), "{errors:?}");
        assert!(errors.iter().any(|e| e == "npc 'priya': equipment 'no_such_jacket' is not a known object"), "{errors:?}");
    }
}
