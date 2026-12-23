use std::collections::{BTreeMap, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::hex::EvolutionStage;

// ---------------------------------------------------------------------------
// Category
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObjectCategory {
    // Carriable items
    Weapon,
    Armor,
    Tool,
    Consumable,
    Component,   // crafting material / stackable resource
    Container,   // carried container (backpack, bag)
    Data,        // notes, books, data chips — primarily read
    Currency,
    TradeGood,
    Quest,
    Bonded,      // soul-bound / unique personal item
    // Fixed-in-place (formerly Fixture)
    Structural,       // walls, gates, doors, fences
    CraftingStation,  // forge, workbench, terminal
    Environmental,    // plants, terrain features, ambient scenery
    Toggle,           // switches, levers, control panels
    Commerce,         // vendor terminals, trading posts
    Coherence,        // alien growths, coherence emitters
}

impl ObjectCategory {
    pub fn is_fixture(&self) -> bool {
        matches!(self,
            ObjectCategory::Structural
            | ObjectCategory::CraftingStation
            | ObjectCategory::Environmental
            | ObjectCategory::Toggle
            | ObjectCategory::Commerce
            | ObjectCategory::Coherence
        )
    }
}

// ---------------------------------------------------------------------------
// EquipSlot  (which slot on the body an item occupies when equipped)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EquipSlot {
    MainHand,
    OffHand,
    Head,
    Neck,
    #[serde(alias = "body")]
    Torso,
    Back,
    Waist,
    Hands,
    /// Templates say "ring"; a ring goes on whichever ring finger is free.
    #[serde(rename = "ring")]
    RingLeft,
    #[serde(rename = "ring_right")]
    RingRight,
    Legs,
    Feet,
}

impl EquipSlot {
    pub fn all() -> [EquipSlot; 12] {
        [EquipSlot::MainHand, EquipSlot::OffHand, EquipSlot::Head, EquipSlot::Neck,
         EquipSlot::Torso, EquipSlot::Back, EquipSlot::Waist, EquipSlot::Hands,
         EquipSlot::RingLeft, EquipSlot::RingRight, EquipSlot::Legs, EquipSlot::Feet]
    }

    /// Where something made for this slot can go, in the order tried.
    pub fn positions(self) -> Vec<EquipSlot> {
        match self {
            EquipSlot::RingLeft | EquipSlot::RingRight => vec![EquipSlot::RingLeft, EquipSlot::RingRight],
            other                                      => vec![other],
        }
    }

    /// The slot named as a kind of place, for messages that cover both ring fingers.
    pub fn kind(self) -> &'static str {
        match self {
            EquipSlot::RingLeft | EquipSlot::RingRight => "ring finger",
            other                                      => other.label(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EquipSlot::MainHand  => "main hand",
            EquipSlot::OffHand   => "off hand",
            EquipSlot::Head      => "head",
            EquipSlot::Neck      => "neck",
            EquipSlot::Torso     => "torso",
            EquipSlot::Back      => "back",
            EquipSlot::Waist     => "waist",
            EquipSlot::Hands     => "hands",
            EquipSlot::RingLeft  => "left ring finger",
            EquipSlot::RingRight => "right ring finger",
            EquipSlot::Legs      => "legs",
            EquipSlot::Feet      => "feet",
        }
    }
}

// ---------------------------------------------------------------------------
// FixturePermanence  (moved here from fixture.rs)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FixturePermanence {
    /// Blocks Area devolution below minimum_stage.
    Permanent,
    /// Can be removed by devolution without dissonance.
    Degradable,
}

impl Default for FixturePermanence {
    fn default() -> Self { FixturePermanence::Degradable }
}

// ---------------------------------------------------------------------------
// Flags  (composable boolean traits)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObjectFlag {
    // Behaviour restrictions
    NoDrop,
    NoSell,
    NoGive,
    NoTrade,
    Bonded,       // bound to the character who picks it up

    // Provenance / origin
    EarthOrigin,      // manufactured on Earth before the mission
    CorporateIssue,   // standard Corporate kit, may be Earth or colony-made
    SettlerMade,      // crafted by colonists
    AlienMade,        // alien artefact or alien-manufactured
    Salvaged,         // recovered from wreckage or debris

    // Properties
    Stackable,        // can stack in inventory (components, currency)
    TwoHanded,        // requires both hands (weapons, large tools)
    LightSource,      // emits light when active
    Perishable,       // degrades over time (food, medicine, organic)
    Restricted,       // requires Corporate authorisation to possess/use
    Hidden,           // not visible in room_look without searching
    Quest,            // marks a key story item
    Personal,         // a fixture container whose contents belong to each character separately
    Closeable,        // a container that opens and closes; it starts closed
    ClearingTool,     // usable with `blaze` to clear trails in the wilderness
}

// ---------------------------------------------------------------------------
// Weight  (encumbrance — how much it burdens the carrier)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    Tiny,    // coin, small tool, folded note
    Light,   // knife, comm unit, paperback
    Medium,  // medkit, short sword, full canteen
    Heavy,   // rifle, armour plate, power cell
}

impl Default for Weight {
    fn default() -> Self { Weight::Light }
}

// ---------------------------------------------------------------------------
// Volume  (size class — what it fits in, and how much room it takes)
// ---------------------------------------------------------------------------

/// Ordered smallest first: an item fits only in a container at least its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Volume {
    Tiny,    // fits in a pocket: coins, pills, data chips
    Small,   // fits in a bag: knife, book, comm unit
    Medium,  // takes a slot: medkit, short sword, lantern
    Large,   // needs a backpack or both arms: rifle, sleeping bag, crate
    Huge,    // barely portable: generator, crate of supplies
}

impl Default for Volume {
    fn default() -> Self { Volume::Small }
}

// ---------------------------------------------------------------------------
// Material  (what it is made of — drives salvage, repair, coherence effects)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Material {
    Metal,         // ferrous or alloy — salvageable at the forge
    Composite,     // human-engineered mixed materials
    Fabric,        // cloth, synthetic fibre, woven materials
    Organic,       // biological, Earth-origin (leather, wood, paper, food)
    AlienOrganic,  // biological, alien-origin — coherence-sensitive
    Electronic,    // circuit boards, sensors, comm hardware
    Paper,         // documents, books, printed media
    Ceramic,       // high-heat, brittle, often structural
    Crystal,       // alien mineral formations — coherence-sensitive
    Unknown,       // unidentified material
}

impl Default for Material {
    fn default() -> Self { Material::Unknown }
}

// ---------------------------------------------------------------------------
// Condition  (current state of the instance)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    Pristine,
    Good,
    Worn,
    Damaged,
    Broken,
}

impl Condition {
    pub fn label(&self) -> &'static str {
        match self {
            Condition::Pristine => "pristine",
            Condition::Good     => "good",
            Condition::Worn     => "worn",
            Condition::Damaged  => "damaged",
            Condition::Broken   => "broken",
        }
    }

    /// The label in a color running from green (pristine) to bright red (broken).
    pub fn colored_label(&self) -> String {
        let color = match self {
            Condition::Pristine => "G",
            Condition::Good     => "g",
            Condition::Worn     => "Y",
            Condition::Damaged  => "r",
            Condition::Broken   => "R",
        };
        format!("{{{color}}}{}{{/}}", self.label())
    }
}

impl Default for Condition {
    fn default() -> Self { Condition::Good }
}

// ---------------------------------------------------------------------------
// ObjectTemplate  (the blueprint — shared by all instances of this object)
// ---------------------------------------------------------------------------

/// In data: `"study": {"teaches": ["medicine"]}`, `"study": "reader"` or
/// `"study": "archive"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StudyUse {
    /// A source studied at the specialist rate: skill ids from `skills.json`.
    Teaches(Vec<String>),
    /// A handheld device that reads data chips.
    Reader,
    /// A terminal holding the Earth archive; it also reads data chips.
    Archive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Treatment {
    /// A skill id from `data/world/skills.json`.
    pub skill:      String,
    /// How hard the treatment is, in skill points.
    pub difficulty: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObjectTemplate {
    pub id:          String,
    /// Match names — first is canonical. Used for `get`, `examine`, etc.
    pub names:       Vec<String>,
    /// Short form shown in inventory listings: "a hunting knife".
    #[serde(default)]
    pub short:       String,
    /// One-liner shown when a carriable object is on the floor. Fixtures use state_lines instead.
    #[serde(default)]
    pub room_look:   String,
    /// Full text shown on `examine <obj>`.
    pub description: String,
    /// The quick glance shown on `look <obj>`; the description when absent.
    #[serde(default)]
    pub look:        Option<String>,
    /// Text shown on `read <obj>` (Data category). Falls back to description if absent.
    #[serde(default)]
    pub read:        Option<String>,
    pub category:    ObjectCategory,
    #[serde(default)]
    pub weight:      Weight,
    /// Size class: what it fits in, and how much room it takes there.
    /// Older files call it `bulk`.
    #[serde(default, alias = "bulk")]
    pub volume:      Volume,
    /// What the object is made of — drives salvage, repair, and coherence interactions.
    #[serde(default)]
    pub material:    Material,
    #[serde(default)]
    pub flags:       Vec<ObjectFlag>,
    #[serde(default)]
    pub value:       u32,
    /// Which equipment slot this item occupies. Required for Armor; Weapon → main_hand via `wield`.
    #[serde(default)]
    pub equip_slot:  Option<EquipSlot>,

    // --- Fixture-specific fields (None / false for regular carriable objects) ---

    /// State key → one-liner shown at room entry. Key "default" is the fallback.
    /// If set, this object is treated as a fixed fixture (not pickable).
    #[serde(default)]
    pub state_lines:      Option<HashMap<String, String>>,
    /// Whether this fixture blocks Area devolution.
    #[serde(default)]
    pub permanence:       Option<FixturePermanence>,
    /// Permanent fixtures set this to the lowest EvolutionStage the Area may devolve to.
    #[serde(default)]
    pub minimum_stage:    Option<EvolutionStage>,
    /// If set, entering this fixture moves the player into the given Room.
    #[serde(default)]
    pub connects_to_room: Option<u32>,
    /// If set, auto-entry only triggers when the player moves in this direction.
    #[serde(default)]
    pub direction:        Option<String>,
    /// If true, the state key is driven by global Coherence level instead of instance state.
    #[serde(default)]
    pub coherence_driven: bool,
    /// Persist state across reboots (crafting stations, toggles that matter).
    #[serde(default)]
    pub persist_state:    bool,

    // --- Consumable fields ---

    /// HP restored when consumed. 0 = no healing (purely flavour or side-effect).
    #[serde(default)]
    pub health_restore:  u32,
    /// Message shown to the player on consume. Defaults to a generic "You consume <short>."
    #[serde(default)]
    pub consume_message: Option<String>,
    /// Using it on a wound is a skill check: success heals the full
    /// `health_restore`, failure half, and the use trains the skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub treatment:       Option<Treatment>,
    /// What the item does for `study`: a data chip's skills, a handheld
    /// reader, or an archive terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study:           Option<StudyUse>,
    /// Skills this object (ruin, monument, etc.) can teach for Insight (`learn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teaches:         Option<crate::skills::Teaches>,

    // --- Container fields ---

    /// Room inside, in volume points (`carrying.volume` in `data/world/stats.json`);
    /// an item fits only if it is no bigger than the container itself. 0 means
    /// it is not a container.
    #[serde(default)]
    pub capacity: u32,
}

impl ObjectTemplate {
    /// By template alone; prefer `ObjectInstance::matches`, which also knows
    /// a name given to the one object.
    pub fn matches_name(&self, input: &str) -> bool {
        crate::names::name_matches(input, &self.names, &self.short)
    }

    pub fn is_stackable(&self) -> bool {
        self.flags.contains(&ObjectFlag::Stackable)
    }

    pub fn is_container(&self) -> bool {
        self.capacity > 0
    }

    pub fn is_no_drop(&self) -> bool {
        self.flags.contains(&ObjectFlag::NoDrop) || self.is_quest()
    }

    /// A quest item, by category or by the QUEST flag on another category.
    pub fn is_quest(&self) -> bool {
        matches!(self.category, ObjectCategory::Quest) || self.flags.contains(&ObjectFlag::Quest)
    }

    /// Left out of what a player sees until they find it with `search`.
    pub fn is_hidden(&self) -> bool {
        self.flags.contains(&ObjectFlag::Hidden)
    }

    pub fn is_closeable(&self) -> bool {
        self.flags.contains(&ObjectFlag::Closeable)
    }

    pub fn is_personal(&self) -> bool {
        self.flags.contains(&ObjectFlag::Personal)
    }

    pub fn is_bonded_flag(&self) -> bool {
        self.flags.contains(&ObjectFlag::Bonded)
            || matches!(self.category, ObjectCategory::Bonded)
    }
}

// ---------------------------------------------------------------------------
// ObjectInstance  (a single copy of a template that exists in the world)
// ---------------------------------------------------------------------------

/// The position of the object a player's words name best: a keyword match
/// anywhere in the list beats a match on a word of a shown name, so "seal"
/// finds the embossing seal, not a sealed vial listed before it.
pub fn best_match<'a>(objects: impl IntoIterator<Item = &'a ObjectInstance>, input: &str,
                      registry: &ObjectRegistry) -> Option<usize> {
    objects.into_iter().enumerate()
        .filter_map(|(i, o)| o.match_rank(input, registry).map(|r| (r, i)))
        .min()
        .map(|(_, i)| i)
}

/// A specific copy of an ObjectTemplate that exists in the world at runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectInstance {
    pub id:          String,
    pub template_id: String,
    #[serde(default)]
    pub condition:   Condition,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub custom_desc: Option<String>,
    /// Current state key for stateful fixtures (e.g. "open", "closed"). None = "default".
    #[serde(default)]
    pub state:       Option<String>,
    /// Stack size. Always 1 for non-stackable items. Stackable items merge on pickup.
    #[serde(default = "default_quantity")]
    pub quantity:    u32,
    /// Items stored inside this container. Empty for non-containers.
    #[serde(default)]
    pub contents:    Vec<ObjectInstance>,
    /// Set when a Bonded item is first picked up. Only this character_id may use or carry it.
    #[serde(default)]
    pub bound_to:    Option<String>,
    /// Facts about this one item that later systems read, such as the
    /// `field` of a knowledge chip chosen at character creation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties:  BTreeMap<String, String>,
    /// Game time a player dropped this on the floor; it decays after a while.
    /// None for anything placed by the world files or not on a floor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_at:  Option<u64>,
}

fn default_quantity() -> u32 { 1 }

/// Removes every item bound to `owner` from `objects`, including items inside
/// containers at any depth. Returns how many were removed.
pub fn remove_bound(objects: &mut Vec<ObjectInstance>, owner: &str) -> usize {
    let before = objects.len();
    objects.retain(|o| o.bound_to.as_deref() != Some(owner));
    let mut removed = before - objects.len();
    for obj in objects.iter_mut() {
        removed += remove_bound(&mut obj.contents, owner);
    }
    removed
}

impl ObjectInstance {
    pub fn new(template_id: impl Into<String>) -> Self {
        ObjectInstance {
            id:          Uuid::new_v4().to_string(),
            template_id: template_id.into(),
            condition:   Condition::Good,
            custom_name: None,
            custom_desc: None,
            state:       None,
            quantity:    1,
            contents:    vec![],
            bound_to:    None,
            properties:  BTreeMap::new(),
            dropped_at:  None,
        }
    }

    pub fn new_stack(template_id: impl Into<String>, quantity: u32) -> Self {
        ObjectInstance { quantity, ..Self::new(template_id) }
    }

    pub fn with_condition(mut self, condition: Condition) -> Self {
        self.condition = condition;
        self
    }

    /// Whether a player's words name this object: its template's keywords, or
    /// any part of the name shown, including a name given at creation.
    pub fn matches(&self, input: &str, registry: &ObjectRegistry) -> bool {
        self.match_rank(input, registry).is_some()
    }

    /// How well a player's words name this object: 0 for a keyword, 1 for
    /// words of its shown name, None for no match. Lower wins.
    pub fn match_rank(&self, input: &str, registry: &ObjectRegistry) -> Option<u8> {
        let keywords = registry.get(&self.template_id).map_or(&[][..], |t| t.names.as_slice());
        if crate::names::keyword_matches(input, keywords) {
            Some(0)
        } else if crate::names::words_match(input, self.short(registry)) {
            Some(1)
        } else {
            None
        }
    }

    pub fn short<'a>(&'a self, registry: &'a ObjectRegistry) -> &'a str {
        self.custom_name.as_deref()
            .or_else(|| registry.get(&self.template_id).map(|t| t.short.as_str()))
            .unwrap_or("an unknown object")
    }

    /// The line shown when this object is present in a room.
    /// Fixtures use state_lines (keyed by instance state); carriable objects use room_look.
    pub fn visible_line<'a>(&'a self, registry: &'a ObjectRegistry) -> &'a str {
        let tmpl = match registry.get(&self.template_id) {
            Some(t) => t,
            None    => return "",
        };
        if let Some(state_lines) = &tmpl.state_lines {
            let key = self.state.as_deref().unwrap_or("default");
            return state_lines.get(key)
                .or_else(|| state_lines.get("default"))
                .map(|s| s.as_str())
                .unwrap_or("");
        }
        tmpl.room_look.as_str()
    }

    pub fn room_look<'a>(&'a self, registry: &'a ObjectRegistry) -> &'a str {
        registry.get(&self.template_id)
            .map(|t| t.room_look.as_str())
            .unwrap_or("An object lies here.")
    }

    pub fn description<'a>(&'a self, registry: &'a ObjectRegistry) -> &'a str {
        if let Some(desc) = &self.custom_desc {
            return desc.as_str();
        }
        registry.get(&self.template_id)
            .map(|t| t.description.as_str())
            .unwrap_or("You see nothing special.")
    }
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

/// Global lookup: template_id → ObjectTemplate. Built at load time, read-only during play.
pub type ObjectRegistry = HashMap<String, ObjectTemplate>;
