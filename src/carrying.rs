//! Weight and volume: how much a character can carry, and what fits in what.
//! Every number is in `carrying` in `data/world/stats.json`.

use serde::Deserialize;

use crate::mob::player::Player;
use crate::world::object::{EquipSlot, ObjectInstance, ObjectRegistry, ObjectTemplate, Volume, Weight};

pub const HAULING: &str = "hauling";

/// Weights are in tenths of a kilogram, so a tiny item can weigh 0.1 kg.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Carrying {
    pub weight:   WeightTable,
    /// Room each size takes in a container, in volume points.
    pub volume:   VolumeTable,
    /// What anyone can carry, before Strength and Hauling.
    pub base:     u32,
    pub per_str:  u32,
    /// Added for each point of Hauling.
    pub per_hauling: u32,
    /// Walking outdoors with at least this share of the limit trains Hauling.
    pub hauling_from: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WeightTable { pub tiny: u32, pub light: u32, pub medium: u32, pub heavy: u32 }

#[derive(Debug, Clone, Deserialize)]
pub struct VolumeTable { pub tiny: u32, pub small: u32, pub medium: u32, pub large: u32, pub huge: u32 }

impl Default for Carrying {
    fn default() -> Self {
        Carrying {
            weight: WeightTable { tiny: 1, light: 10, medium: 30, heavy: 100 },
            volume: VolumeTable { tiny: 1, small: 10, medium: 40, large: 120, huge: 400 },
            base: 200, per_str: 30, per_hauling: 2, hauling_from: 0.5,
        }
    }
}

/// Why an item will not go in a container.
#[derive(Debug, PartialEq)]
pub enum Misfit {
    /// Bigger than the container itself.
    TooBig,
    /// It would fit, but not with what is in there now.
    NoRoom,
}

impl Carrying {
    pub fn class_weight(&self, w: Weight) -> u32 {
        match w {
            Weight::Tiny   => self.weight.tiny,
            Weight::Light  => self.weight.light,
            Weight::Medium => self.weight.medium,
            Weight::Heavy  => self.weight.heavy,
        }
    }

    pub fn class_volume(&self, v: Volume) -> u32 {
        match v {
            Volume::Tiny   => self.volume.tiny,
            Volume::Small  => self.volume.small,
            Volume::Medium => self.volume.medium,
            Volume::Large  => self.volume.large,
            Volume::Huge   => self.volume.huge,
        }
    }

    /// The object, its whole stack and everything inside it.
    pub fn weight_of(&self, obj: &ObjectInstance, registry: &ObjectRegistry) -> u32 {
        let own = registry.get(&obj.template_id).map_or(0, |t| self.class_weight(t.weight));
        obj.contents.iter().fold(own.saturating_mul(obj.quantity), |w, o| w.saturating_add(self.weight_of(o, registry)))
    }

    /// Room the whole stack takes. A container takes its own room, full or not.
    pub fn volume_of(&self, obj: &ObjectInstance, registry: &ObjectRegistry) -> u32 {
        registry.get(&obj.template_id).map_or(0, |t| self.class_volume(t.volume)).saturating_mul(obj.quantity)
    }

    /// What the player carries and wears, in tenths of a kilogram. The locker
    /// is not carried.
    pub fn load(&self, p: &Player, registry: &ObjectRegistry) -> u32 {
        let worn = EquipSlot::all().into_iter().filter_map(|s| p.equipment.slot(s).as_ref());
        p.inventory.iter().chain(worn).fold(0, |w, o| w.saturating_add(self.weight_of(o, registry)))
    }

    /// The most the player can carry, in tenths of a kilogram.
    pub fn limit(&self, p: &Player) -> u32 {
        let hauling = u32::from(p.skills.value(HAULING).0) / 10;
        self.base.saturating_add(self.per_str.saturating_mul(u32::from(p.stats.abilities.str)))
            .saturating_add(self.per_hauling.saturating_mul(hauling))
    }

    /// Whether `item` can go in a container of this template holding `held`.
    /// Something stacking onto a stack already inside still needs the room.
    pub fn fits(&self, container: &ObjectTemplate, held: &[ObjectInstance], item: &ObjectInstance,
                registry: &ObjectRegistry) -> Result<(), Misfit> {
        let Some(t) = registry.get(&item.template_id) else { return Ok(()) };
        if t.volume > container.volume {
            return Err(Misfit::TooBig);
        }
        let used = held.iter().fold(0u32, |v, o| v.saturating_add(self.volume_of(o, registry)));
        if used.saturating_add(self.volume_of(item, registry)) > container.capacity {
            return Err(Misfit::NoRoom);
        }
        Ok(())
    }

    /// How many of a stack fit in the room left; 0 when none do.
    pub fn how_many_fit(&self, container: &ObjectTemplate, held: &[ObjectInstance], item: &ObjectInstance,
                        registry: &ObjectRegistry) -> u32 {
        let Some(t) = registry.get(&item.template_id) else { return 0 };
        let each = self.class_volume(t.volume);
        if t.volume > container.volume {
            return 0;
        }
        if each == 0 {
            return item.quantity;
        }
        let used = held.iter().fold(0u32, |v, o| v.saturating_add(self.volume_of(o, registry)));
        (container.capacity.saturating_sub(used) / each).min(item.quantity)
    }
}

/// Tenths of a kilogram as text, such as "12.5 kg".
pub fn kg(tenths: u32) -> String {
    format!("{}.{} kg", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(id: &str, weight: &str, volume: &str, capacity: u32) -> ObjectTemplate {
        serde_json::from_value(serde_json::json!({
            "id": id, "names": [id], "short": format!("a {id}"), "room_look": "", "description": "",
            "category": if capacity > 0 { "container" } else { "component" },
            "weight": weight, "volume": volume, "capacity": capacity, "flags": ["STACKABLE"],
        })).unwrap()
    }

    fn registry() -> ObjectRegistry {
        [template("coin", "tiny", "tiny", 0), template("rifle", "heavy", "large", 0),
         template("knife", "light", "small", 0), template("pouch", "light", "small", 20),
         template("pack", "light", "medium", 100)]
            .into_iter().map(|t| (t.id.clone(), t)).collect()
    }

    #[test]
    fn weight_counts_stacks_and_contents() {
        let (c, r) = (Carrying::default(), registry());
        assert_eq!(c.weight_of(&ObjectInstance::new_stack("coin", 30), &r), 30);
        let mut pack = ObjectInstance::new("pack");
        pack.contents.push(ObjectInstance::new("knife"));
        pack.contents.push(ObjectInstance::new_stack("coin", 5));
        assert_eq!(c.weight_of(&pack, &r), 10 + 10 + 5, "the pack, the knife and the coins");
        assert_eq!(kg(25), "2.5 kg");
        assert_eq!(c.weight_of(&ObjectInstance::new_stack("rifle", u32::MAX), &r), u32::MAX, "a huge stack saturates");
    }

    #[test]
    fn size_and_room_decide_what_fits() {
        let (c, r) = (Carrying::default(), registry());
        let pouch = &r["pouch"];
        assert_eq!(c.fits(pouch, &[], &ObjectInstance::new("rifle"), &r), Err(Misfit::TooBig));
        assert_eq!(c.fits(pouch, &[], &ObjectInstance::new("knife"), &r), Ok(()));
        let full = [ObjectInstance::new("knife"), ObjectInstance::new("knife")];
        assert_eq!(c.fits(pouch, &full, &ObjectInstance::new("knife"), &r), Err(Misfit::NoRoom));
        assert_eq!(c.how_many_fit(pouch, &full[..1], &ObjectInstance::new_stack("coin", 50), &r), 10);
        assert_eq!(c.how_many_fit(pouch, &[], &ObjectInstance::new("rifle"), &r), 0);
    }

    #[test]
    fn the_limit_grows_with_strength_and_hauling() {
        let c = Carrying::default();
        let loc = crate::world::PlayerLocation::room(1);
        let mut p = Player::new(crate::mob::MobCore::new(1, "X", 100, loc), "x");
        p.stats.abilities.str = 10;
        assert_eq!(c.limit(&p), 500, "50 kg at STR 10");
        p.skills.set_value(HAULING, crate::skills::Tenths(500));
        assert_eq!(c.limit(&p), 600, "Hauling 50 adds 10 kg");
    }
}
