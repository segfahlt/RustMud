use serde::{Deserialize, Serialize};

use crate::faction::Faction;
use crate::world::{ObjectInstance, ObjectRegistry, PlayerLocation};
use crate::world::object::EquipSlot;
use super::core::MobCore;
use super::Mobile;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Equipment {
    #[serde(default)]
    pub main_hand: Option<ObjectInstance>,
    #[serde(default)]
    pub off_hand:  Option<ObjectInstance>,
    #[serde(default)]
    pub body:      Option<ObjectInstance>,
    #[serde(default)]
    pub head:      Option<ObjectInstance>,
    #[serde(default)]
    pub hands:     Option<ObjectInstance>,
    #[serde(default)]
    pub feet:      Option<ObjectInstance>,
}

impl Equipment {
    pub fn slot(&self, slot: EquipSlot) -> &Option<ObjectInstance> {
        match slot {
            EquipSlot::MainHand => &self.main_hand,
            EquipSlot::OffHand  => &self.off_hand,
            EquipSlot::Body     => &self.body,
            EquipSlot::Head     => &self.head,
            EquipSlot::Hands    => &self.hands,
            EquipSlot::Feet     => &self.feet,
        }
    }

    pub fn slot_mut(&mut self, slot: EquipSlot) -> &mut Option<ObjectInstance> {
        match slot {
            EquipSlot::MainHand => &mut self.main_hand,
            EquipSlot::OffHand  => &mut self.off_hand,
            EquipSlot::Body     => &mut self.body,
            EquipSlot::Head     => &mut self.head,
            EquipSlot::Hands    => &mut self.hands,
            EquipSlot::Feet     => &mut self.feet,
        }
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
    /// The outdoor Area the player last entered a building from.
    pub last_area:    Option<PlayerLocation>,
    /// Cached from session permissions — controls admin-only display (e.g. room IDs).
    pub is_admin:     bool,
    /// Cached from the character file — determines who hears faction channel chat.
    pub faction:      Faction,
    /// None follows the client's reported window; a page length of 0 turns paging off.
    pub preferred_page_length: Option<u16>,
    pub preferred_page_width:  Option<u16>,
    /// Contents of the character's own locker; see `ObjectTemplate::is_personal`.
    pub locker:       Vec<ObjectInstance>,
    /// Each player opens their own locker, so this lives on the player, not on
    /// the shared fixture. Not saved: the locker is closed again at login.
    pub locker_open:  bool,
    /// Profession id from data/world/creation.json; None for characters made before professions.
    pub profession:   Option<String>,
    /// What others see when they examine this character.
    pub description:  Option<String>,
    /// From the character file; None for characters made before appearances.
    pub appearance:   Option<crate::appearance::Appearance>,
}

impl Player {
    pub fn new(core: MobCore, player_id: impl Into<String>) -> Self {
        Player {
            core,
            character_id: player_id.into(),
            inventory:    vec![],
            equipment:    Equipment::default(),
            last_area:    None,
            is_admin:     false,
            faction:      Faction::default(),
            preferred_page_length: None,
            preferred_page_width:  None,
            locker:       vec![],
            locker_open:  false,
            profession:   None,
            description:  None,
            appearance:   None,
        }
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
