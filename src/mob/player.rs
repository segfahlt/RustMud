use serde::{Deserialize, Serialize};

use crate::faction::Faction;
use crate::world::{ObjectInstance, ObjectRegistry};
use crate::world::object::EquipSlot;
use super::core::MobCore;
use super::Mobile;

/// One item in an NPC's or creature's `equipment` list: an object id, or a
/// worn container and what starts inside it, such as a holster and its pistol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Gear {
    Plain(String),
    Holding(GearHolding),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GearHolding {
    pub id:       String,
    pub contents: Vec<String>,
}

impl Gear {
    pub fn id(&self) -> &str {
        match self {
            Gear::Plain(id)   => id,
            Gear::Holding(h)  => &h.id,
        }
    }

    pub fn contents(&self) -> &[String] {
        match self {
            Gear::Plain(_)   => &[],
            Gear::Holding(h) => &h.contents,
        }
    }
}

impl From<&str> for Gear {
    fn from(id: &str) -> Self {
        Gear::Plain(id.to_string())
    }
}

/// Whether a player is on their feet, resting, or asleep.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Posture {
    #[default]
    Standing,
    Resting,
    Sleeping,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Equipment {
    #[serde(default)]
    pub main_hand:  Option<ObjectInstance>,
    #[serde(default)]
    pub off_hand:   Option<ObjectInstance>,
    #[serde(default)]
    pub head:       Option<ObjectInstance>,
    #[serde(default)]
    pub neck:       Option<ObjectInstance>,
    #[serde(default, alias = "body")]
    pub torso:      Option<ObjectInstance>,
    #[serde(default)]
    pub back:       Option<ObjectInstance>,
    #[serde(default)]
    pub waist:      Option<ObjectInstance>,
    #[serde(default)]
    pub hands:      Option<ObjectInstance>,
    #[serde(default)]
    pub ring_left:  Option<ObjectInstance>,
    #[serde(default)]
    pub ring_right: Option<ObjectInstance>,
    #[serde(default)]
    pub legs:       Option<ObjectInstance>,
    #[serde(default)]
    pub feet:       Option<ObjectInstance>,
}

impl Equipment {
    pub fn slot(&self, slot: EquipSlot) -> &Option<ObjectInstance> {
        match slot {
            EquipSlot::MainHand  => &self.main_hand,
            EquipSlot::OffHand   => &self.off_hand,
            EquipSlot::Head      => &self.head,
            EquipSlot::Neck      => &self.neck,
            EquipSlot::Torso     => &self.torso,
            EquipSlot::Back      => &self.back,
            EquipSlot::Waist     => &self.waist,
            EquipSlot::Hands     => &self.hands,
            EquipSlot::RingLeft  => &self.ring_left,
            EquipSlot::RingRight => &self.ring_right,
            EquipSlot::Legs      => &self.legs,
            EquipSlot::Feet      => &self.feet,
        }
    }

    /// The first empty position for something made for `slot`, if any.
    pub fn free_position(&self, slot: EquipSlot) -> Option<EquipSlot> {
        slot.positions().into_iter().find(|s| self.slot(*s).is_none())
    }

    /// The two-handed weapon in the main hand, which leaves no off hand free.
    pub fn two_handed<'a>(&'a self, registry: &ObjectRegistry) -> Option<&'a ObjectInstance> {
        self.main_hand.as_ref().filter(|o| registry.get(&o.template_id)
            .is_some_and(|t| t.flags.contains(&crate::world::object::ObjectFlag::TwoHanded)))
    }

    pub fn slot_mut(&mut self, slot: EquipSlot) -> &mut Option<ObjectInstance> {
        match slot {
            EquipSlot::MainHand  => &mut self.main_hand,
            EquipSlot::OffHand   => &mut self.off_hand,
            EquipSlot::Head      => &mut self.head,
            EquipSlot::Neck      => &mut self.neck,
            EquipSlot::Torso     => &mut self.torso,
            EquipSlot::Back      => &mut self.back,
            EquipSlot::Waist     => &mut self.waist,
            EquipSlot::Hands     => &mut self.hands,
            EquipSlot::RingLeft  => &mut self.ring_left,
            EquipSlot::RingRight => &mut self.ring_right,
            EquipSlot::Legs      => &mut self.legs,
            EquipSlot::Feet      => &mut self.feet,
        }
    }

    /// Dresses an NPC or creature from its template's list of object ids:
    /// worn things in their equip slot, weapons in the main hand, as a
    /// player would wear and wield them. The second part lists what could not
    /// be put on, for the builder; everything else is still worn.
    pub fn outfit(gear: &[Gear], registry: &ObjectRegistry) -> (Equipment, Vec<String>) {
        use crate::world::object::{ObjectCategory, ObjectFlag};
        let mut worn = Equipment::default();
        let mut problems = Vec::new();
        for item in gear {
            let id = item.id();
            let Some(tmpl) = registry.get(id) else {
                problems.push(format!("equipment '{id}' is not a known object"));
                continue;
            };
            // The same order as a player's `equip`: the item's own slot, then the main hand for a weapon.
            let slot = match (&tmpl.category, tmpl.equip_slot) {
                (_, Some(s)) if s != EquipSlot::MainHand => s,
                (ObjectCategory::Weapon, _)              => EquipSlot::MainHand,
                _ => {
                    problems.push(format!("equipment '{id}' cannot be worn or wielded"));
                    continue;
                }
            };
            let two_handed = slot == EquipSlot::MainHand && tmpl.flags.contains(&ObjectFlag::TwoHanded);
            let Some(position) = worn.free_position(slot) else {
                problems.push(format!("equipment '{id}' needs the {} slot, which is already taken", slot.kind()));
                continue;
            };
            if two_handed && worn.off_hand.is_some() {
                problems.push(format!("equipment '{id}' takes both hands, but the off hand is already taken"));
                continue;
            }
            if position == EquipSlot::OffHand && worn.two_handed(registry).is_some() {
                problems.push(format!("equipment '{id}' needs the off hand, but a two-handed weapon is held"));
                continue;
            }
            let mut obj = ObjectInstance::new(id);
            let inside = item.contents();
            if !inside.is_empty() && !tmpl.is_container() {
                problems.push(format!("equipment '{id}' is not a container, so it cannot hold anything"));
            } else if inside.len() > tmpl.capacity as usize {
                problems.push(format!("equipment '{id}' holds at most {} things", tmpl.capacity));
            }
            for content in inside {
                if registry.contains_key(content) {
                    obj.contents.push(ObjectInstance::new(content.as_str()));
                } else {
                    problems.push(format!("equipment '{id}': '{content}' inside it is not a known object"));
                }
            }
            *worn.slot_mut(position) = Some(obj);
        }
        (worn, problems)
    }

    pub fn is_empty(&self) -> bool {
        EquipSlot::all().into_iter().all(|s| self.slot(s).is_none())
    }

    /// Removes every equipped item bound to `owner`, and any bound item inside one.
    pub fn remove_bound(&mut self, owner: &str) -> usize {
        let mut removed = 0;
        for slot in EquipSlot::all() {
            let held = self.slot_mut(slot);
            match held {
                Some(obj) if obj.bound_to.as_deref() == Some(owner) => {
                    *held = None;
                    removed += 1;
                }
                Some(obj) => removed += crate::world::object::remove_bound(&mut obj.contents, owner),
                None      => {}
            }
        }
        removed
    }

    /// Returns the slot holding the item `input` names best.
    pub fn find_equipped(&self, input: &str, registry: &ObjectRegistry) -> Option<EquipSlot> {
        let held: Vec<(EquipSlot, &ObjectInstance)> = EquipSlot::all().into_iter()
            .filter_map(|s| self.slot(s).as_ref().map(|o| (s, o)))
            .collect();
        crate::world::object::best_match(held.iter().map(|(_, o)| *o), input, registry).map(|i| held[i].0)
    }
}

#[derive(Debug)]
pub struct Player {
    pub core:         MobCore,
    pub character_id: String,
    pub inventory:    Vec<ObjectInstance>,
    pub equipment:    Equipment,
    /// Role names from the character file (`design/roles.md`).
    pub roles:        std::collections::BTreeSet<String>,
    /// Cached from the character file — determines who hears faction channel chat.
    pub faction:      Faction,
    /// None follows the client's reported window; a page length of 0 turns paging off.
    pub preferred_page_length: Option<u16>,
    pub preferred_page_width:  Option<u16>,
    /// Custom prompt format string; None uses `game::prompt::DEFAULT_PROMPT`.
    pub prompt:       Option<String>,
    /// Contents of the character's own locker; see `ObjectTemplate::is_personal`.
    pub locker:       Vec<ObjectInstance>,
    /// Each player opens their own locker, so this lives on the player, not on
    /// the shared fixture. Not saved: the locker is closed again at login.
    pub locker_open:  bool,
    /// Profession id from data/world/creation.json; None for characters made before professions.
    pub profession:   Option<String>,
    /// What others see when they examine this character.
    pub description:  Option<String>,
    /// Facts given at creation, kept until the first description is written from them.
    pub description_facts: Option<String>,
    /// First descriptions asked for from those facts, so a reply that keeps
    /// failing is given up on rather than paid for at every login.
    pub description_tries: u8,
    /// From the character file; None for characters made before appearances.
    pub appearance:   Option<crate::appearance::Appearance>,
    /// What each NPC remembers of this player, by NPC id.
    pub npc_history:  std::collections::HashMap<String, crate::npcs::NpcHistory>,
    pub stats:        crate::stats::CharacterStats,
    pub skills:       crate::skills::CharacterSkills,
    /// Saved skills that `skills.json` no longer defines: out of play, but
    /// written back on every save so a renamed or restored skill keeps them.
    pub unknown_skills: crate::skills::CharacterSkills,
    pub study:        crate::skills::StudyBank,
    pub taught:       crate::game::teaching::Taught,
    /// A `pointbuy` sheet in progress. Not saved: an unfinished sheet starts over.
    pub point_buy:    Option<crate::stats::PointBuy>,
    /// Live monster instance id this player is currently fighting. Not saved.
    pub combat_target: Option<u32>,
    /// Current resting/sleeping state (affects HP, stamina and Composure recovery).
    pub posture:      Posture,
    /// Persistent credits stored at banking terminals (`design/economy.md`).
    pub bank_balance: u64,
}

impl Player {
    pub fn new(core: MobCore, player_id: impl Into<String>) -> Self {
        Player {
            core,
            character_id: player_id.into(),
            inventory:    vec![],
            equipment:    Equipment::default(),
            roles:        std::collections::BTreeSet::new(),
            faction:      Faction::default(),
            preferred_page_length: None,
            preferred_page_width:  None,
            prompt:       None,
            locker:       vec![],
            locker_open:  false,
            profession:   None,
            description:  None,
            description_facts: None,
            description_tries: 0,
            appearance:   None,
            npc_history:  std::collections::HashMap::new(),
            stats:        crate::stats::CharacterStats::default(),
            skills:       crate::skills::CharacterSkills::default(),
            unknown_skills: crate::skills::CharacterSkills::default(),
            study:        crate::skills::StudyBank::default(),
            taught:       crate::game::teaching::Taught::default(),
            point_buy:    None,
            combat_target: None,
            posture:      Posture::Standing,
            bank_balance: 0,
        }
    }

    pub fn max_hp(&self, cfg: &crate::stats::StatsConfig) -> u32 {
        cfg.max_hp(&self.stats.abilities, self.skills.value(crate::skills::CONDITIONING))
    }

    pub fn max_stamina(&self, cfg: &crate::stats::StatsConfig) -> u32 {
        cfg.max_stamina(&self.stats.abilities, self.skills.value(crate::skills::CONDITIONING))
    }
}

impl Mobile for Player {
    fn core(&self) -> &MobCore {
        &self.core
    }

    fn core_mut(&mut self) -> &mut MobCore {
        &mut self.core
    }

    fn describe(&self) -> String {
        format!(
            "[Player] {} ({}/{} HP)",
            self.core.name, self.core.health, self.core.max_health
        )
    }
}

#[cfg(test)]
pub(crate) mod gear_tests {
    use super::*;
    use crate::world::ObjectTemplate;

    /// A wearable or wieldable template: `slot` is an equip slot, or "weapon".
    pub(crate) fn gear(id: &str, slot: &str, two_handed: bool) -> ObjectTemplate {
        let mut v = serde_json::json!({
            "id": id, "names": [id], "short": format!("a {id}"), "room_look": "", "description": format!("The {id}."),
            "category": if slot == "weapon" { "weapon" } else { "armor" },
            "flags": if two_handed { vec!["TWO_HANDED"] } else { vec![] },
        });
        if slot != "weapon" {
            v["equip_slot"] = serde_json::json!(slot);
        }
        serde_json::from_value(v).unwrap()
    }

    fn registry() -> ObjectRegistry {
        let mut r = ObjectRegistry::new();
        for t in [gear("jacket", "torso", false), gear("coat", "torso", false), gear("boots", "feet", false),
                  gear("pistol", "weapon", false), gear("rifle", "weapon", true), gear("buckler", "off_hand", false),
                  gear("band", "ring", false), gear("signet", "ring", false), gear("opal", "ring", false),
                  gear("pack", "back", false)] {
            r.insert(t.id.clone(), t);
        }
        let mut stone = gear("stone", "weapon", false);
        stone.category = crate::world::object::ObjectCategory::Tool;
        stone.equip_slot = None;
        r.insert("stone".into(), stone);
        r
    }

    fn ids(list: &[&str]) -> Vec<Gear> {
        list.iter().map(|s| Gear::from(*s)).collect()
    }

    #[test]
    fn an_outfit_is_worn_where_a_player_would_wear_it() {
        let (worn, problems) = Equipment::outfit(&ids(&["jacket", "boots", "pistol"]), &registry());
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(worn.torso.as_ref().unwrap().template_id, "jacket");
        assert_eq!(worn.feet.as_ref().unwrap().template_id, "boots");
        assert_eq!(worn.main_hand.as_ref().unwrap().template_id, "pistol", "weapons are wielded");
        assert!(!worn.is_empty() && Equipment::default().is_empty());
    }

    #[test]
    fn what_cannot_be_put_on_is_reported_and_the_rest_is_worn() {
        let (worn, problems) = Equipment::outfit(&ids(&["jacket", "coat", "nothing", "stone", "rifle", "buckler"]), &registry());
        assert_eq!(problems, vec![
            "equipment 'coat' needs the torso slot, which is already taken".to_string(),
            "equipment 'nothing' is not a known object".to_string(),
            "equipment 'stone' cannot be worn or wielded".to_string(),
            "equipment 'buckler' needs the off hand, but a two-handed weapon is held".to_string(),
        ]);
        let (_, problems) = Equipment::outfit(&ids(&["buckler", "rifle"]), &registry());
        assert_eq!(problems, vec!["equipment 'rifle' takes both hands, but the off hand is already taken".to_string()]);
        assert_eq!(worn.torso.as_ref().unwrap().template_id, "jacket");
        assert_eq!(worn.main_hand.as_ref().unwrap().template_id, "rifle");
        assert!(worn.off_hand.is_none(), "a two-handed weapon leaves no off hand");
    }

    #[test]
    fn a_worn_container_can_start_with_something_inside() {
        let mut r = registry();
        r.get_mut("pack").unwrap().capacity = 1;
        let gear: Vec<Gear> = serde_json::from_str(r#"["jacket", {"id": "pack", "contents": ["pistol"]}]"#).unwrap();
        let (worn, problems) = Equipment::outfit(&gear, &r);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(worn.back.as_ref().unwrap().contents[0].template_id, "pistol");
        let gear: Vec<Gear> = serde_json::from_str(
            r#"[{"id": "pack", "contents": ["pistol", "boots"]}, {"id": "jacket", "contents": ["ghost"]}]"#).unwrap();
        let (_, problems) = Equipment::outfit(&gear, &r);
        assert_eq!(problems, vec![
            "equipment 'pack' holds at most 1 things".to_string(),
            "equipment 'jacket' is not a container, so it cannot hold anything".to_string(),
            "equipment 'jacket': 'ghost' inside it is not a known object".to_string(),
        ]);
        assert!(serde_json::from_str::<Vec<Gear>>(r#"[{"id": "pack", "contnets": []}]"#).is_err(), "a misspelt field");
    }

    #[test]
    fn a_weapon_with_a_slot_goes_where_a_player_would_put_it() {
        let mut r = registry();
        let mut dagger = gear("dagger", "weapon", false);
        dagger.equip_slot = Some(EquipSlot::OffHand);
        r.insert("dagger".into(), dagger);
        let (worn, problems) = Equipment::outfit(&ids(&["pistol", "dagger"]), &r);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(worn.off_hand.as_ref().unwrap().template_id, "dagger");
    }

    #[test]
    fn two_rings_fit_and_a_third_does_not() {
        let (worn, problems) = Equipment::outfit(&ids(&["band", "signet", "opal", "pack"]), &registry());
        assert_eq!(problems, vec!["equipment 'opal' needs the ring finger slot, which is already taken".to_string()]);
        assert_eq!(worn.ring_left.as_ref().unwrap().template_id, "band");
        assert_eq!(worn.ring_right.as_ref().unwrap().template_id, "signet");
        assert_eq!(worn.back.as_ref().unwrap().template_id, "pack", "anything with a slot can be worn");
    }

    #[test]
    fn old_saves_and_templates_say_body_and_mean_torso() {
        let worn: Equipment = serde_json::from_str(r#"{"body": {"id": "o1", "template_id": "jacket"}}"#).unwrap();
        assert_eq!(worn.torso.as_ref().unwrap().template_id, "jacket");
        assert_eq!(gear("vest", "body", false).equip_slot, Some(EquipSlot::Torso));
        let saved = serde_json::to_string(&worn).unwrap();
        assert!(saved.contains("\"torso\"") && !saved.contains("\"body\""), "{saved}");
    }
}
