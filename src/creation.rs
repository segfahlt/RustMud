//! The character-creation steps after the name: appearance, profession, stats,
//! personal items, descriptions of the personal ones, and a final confirmation. The choices
//! come from data/world/creation.json; the result fills the new character's
//! locker in Cargo Bay 3.

use std::collections::HashSet;
use std::path::Path;

use serde::Deserialize;

use crate::appearance::{Appearance, Field, FIELDS};
use crate::color::escape_player_text;
use crate::mob::Equipment;
use crate::commands::MAX_FACTS_CHARS;
use crate::stats::{Ability, PointBuy, SheetResult, StatsConfig};
use crate::world::{ObjectInstance, ObjectRegistry};

pub const TRANSIT_RECORD: &str = "transit_record";
pub const SURVIVAL_GUIDE: &str = "survival_guide";
const MAX_DESCRIPTION: usize = 300;
const MAX_NAME:        usize = 60;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CreationConfig {
    pub personal_item_count: usize,
    /// Templates every new character is wearing when they wake.
    #[serde(default)]
    pub worn_at_start:       Vec<String>,
    /// Put in every locker, whatever the profession.
    #[serde(default)]
    pub every_locker:        Vec<KitItem>,
    pub professions:         Vec<Profession>,
    pub personal_items:      Vec<PersonalItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profession {
    pub id:           String,
    pub name:         String,
    pub blurb:        String,
    pub skills:       String,
    pub kit:          Vec<KitItem>,
    pub arrival_note: String,
    pub locker_note:  String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KitItem {
    pub template_id: String,
    #[serde(default = "one")]
    pub quantity:    u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PersonalItem {
    pub id:          String,
    pub group:       String,
    pub label:       String,
    pub blurb:       String,
    pub template_id: String,
    #[serde(default = "one")]
    pub quantity:    u32,
    #[serde(default)]
    pub prompt:      Option<ItemPrompt>,
}

/// A question asked after the item is chosen. The answer becomes the item's
/// description (added after the template's) or its name.
#[derive(Debug, Clone, Deserialize)]
pub struct ItemPrompt {
    pub question:    String,
    #[serde(default)]
    pub sets:        PromptSets,
    /// For `sets: name`: the name with `{}` where the answer goes.
    #[serde(default)]
    pub name_format: Option<String>,
    /// When present the player picks one of these instead of writing freely.
    #[serde(default)]
    pub choices:     Vec<Choice>,
    /// The item property that records the chosen id, for systems that act on it.
    #[serde(default)]
    pub property:    Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Choice {
    pub id:    String,
    pub label: String,
}

impl ItemPrompt {
    /// A choice by its number in the list, or by a name only it starts with.
    fn choose(&self, input: &str) -> Option<&Choice> {
        if let Some(n) = pick_number(input, self.choices.len()) {
            return Some(&self.choices[n]);
        }
        let lower = input.to_lowercase();
        if lower.is_empty() {
            return None;
        }
        let matches: Vec<&Choice> = self.choices.iter()
            .filter(|c| c.id.starts_with(&lower) || c.label.to_lowercase().starts_with(&lower))
            .collect();
        match matches[..] {
            [one] => Some(one),
            _     => self.choices.iter().find(|c| c.id == lower || c.label.to_lowercase() == lower),
        }
    }

    /// How an answer reads: the label for a choice, the text itself otherwise.
    fn answer_text<'a>(&'a self, answer: &'a str) -> &'a str {
        self.choices.iter().find(|c| c.id == answer).map_or(answer, |c| c.label.as_str())
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PromptSets {
    #[default]
    Description,
    Name,
}

fn one() -> u32 { 1 }

impl CreationConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn profession(&self, id: &str) -> Option<&Profession> {
        self.professions.iter().find(|p| p.id == id)
    }

    /// Problems that would break creation; empty when the file is usable.
    pub fn validate(&self, registry: &ObjectRegistry) -> Vec<String> {
        let mut errors = Vec::new();
        if self.professions.is_empty() {
            errors.push("no professions".to_string());
        }
        if self.personal_item_count > self.personal_items.len() {
            errors.push(format!("personal_item_count {} is more than the {} items offered",
                self.personal_item_count, self.personal_items.len()));
        }
        for t in [TRANSIT_RECORD, SURVIVAL_GUIDE] {
            if registry.get(t).is_none() {
                errors.push(format!("template '{t}' is missing"));
            }
        }
        let mut worn = Equipment::default();
        for id in &self.worn_at_start {
            match registry.get(id).map(|t| t.equip_slot) {
                None             => errors.push(format!("worn_at_start: unknown template '{id}'")),
                Some(None)       => errors.push(format!("worn_at_start: '{id}' cannot be worn")),
                Some(Some(slot)) => match worn.free_position(slot) {
                    Some(at) => *worn.slot_mut(at) = Some(ObjectInstance::new(id.as_str())),
                    None     => errors.push(format!("worn_at_start: too many items for the {} slot", slot.kind())),
                },
            }
        }
        for k in &self.every_locker {
            if registry.get(&k.template_id).is_none() {
                errors.push(format!("every_locker: unknown template '{}'", k.template_id));
            }
            if k.quantity == 0 {
                errors.push(format!("every_locker: quantity 0 for '{}'", k.template_id));
            }
        }
        let mut ids = HashSet::new();
        for p in &self.professions {
            if !ids.insert(p.id.as_str()) {
                errors.push(format!("profession id '{}' is used twice", p.id));
            }
            for k in &p.kit {
                if registry.get(&k.template_id).is_none() {
                    errors.push(format!("profession '{}': unknown template '{}'", p.id, k.template_id));
                }
                if k.quantity == 0 {
                    errors.push(format!("profession '{}': quantity 0 for '{}'", p.id, k.template_id));
                }
            }
        }
        let mut ids = HashSet::new();
        for i in &self.personal_items {
            if !ids.insert(i.id.as_str()) {
                errors.push(format!("personal item id '{}' is used twice", i.id));
            }
            if registry.get(&i.template_id).is_none() {
                errors.push(format!("personal item '{}': unknown template '{}'", i.id, i.template_id));
            }
            if i.quantity == 0 {
                errors.push(format!("personal item '{}': quantity 0", i.id));
            }
            if let Some(p) = &i.prompt {
                if p.property.is_some() && p.choices.is_empty() {
                    errors.push(format!("personal item '{}': a property needs a list of choices", i.id));
                }
                let mut seen = HashSet::new();
                for choice in &p.choices {
                    if !seen.insert(choice.id.as_str()) {
                        errors.push(format!("personal item '{}': choice '{}' is listed twice", i.id, choice.id));
                    }
                    // Typed answers are lowercased before they are matched against ids.
                    if choice.id != choice.id.to_lowercase() {
                        errors.push(format!("personal item '{}': choice id '{}' must be lowercase", i.id, choice.id));
                    }
                }
                let has_slot = p.name_format.as_deref().is_some_and(|f| f.contains("{}"));
                if p.sets == PromptSets::Name && !has_slot {
                    errors.push(format!("personal item '{}': a name prompt needs a name_format with {{}}", i.id));
                }
            }
        }
        errors
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The appearance sheet.
    Appearance,
    /// Choosing a value for one line of the sheet.
    AppearanceField(Field),
    Profession,
    /// Point-buy, after the profession so its bonus shows.
    Stats,
    Items,
    /// Asking the question of `picks[index]`.
    Describe(usize),
    /// What others notice: the facts the first description is written from.
    Facts,
    /// The AI's description, to accept, retry or refine before entering the game.
    Description,
    Confirm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub item:   usize,
    pub answer: Option<String>,
}

/// A character being created, carried in the session until it is confirmed.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub name:       String,
    pub profession: Option<usize>,
    pub picks:      Vec<Pick>,
    pub step:       Step,
    pub appearance: Appearance,
    /// Made on reaching the Stats step, and kept if the player goes back.
    pub stats:      Option<PointBuy>,
    /// None when skipped: the description is then written from the appearance alone.
    pub facts:      Option<String>,
    /// Whether the AI can write the description during creation; set by the server.
    ai_description: bool,
    /// The latest proposed description. Kept only if the player accepts it.
    description:    Option<String>,
    /// The request being written; a reply to any other is stale and dropped.
    writing:        Option<u64>,
    /// Why the last request gave nothing, shown until the next one.
    description_note: Option<String>,
    /// A request begun here that the server has not yet sent.
    unsent:         Option<u64>,
    /// The request sent and not yet answered. At most one is out at a time
    /// (design/ai.md): a newer one waits until this one comes back.
    in_flight:      Option<u64>,
    requests:       u32,
    /// Where this draft's request numbers start: no two drafts share one, so a
    /// late reply to an abandoned draft can't match a new one.
    request_base:   u64,
}

static NEXT_DRAFT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub enum Outcome {
    /// Still creating; show this text.
    Continue(String),
    /// Confirmed: create the character.
    Finish,
    /// Abandoned: back to the character list.
    Cancel,
}

const FACTS_PROMPT: &str = "{C}=== {W}What do others notice about you?{C} ==={/}\n\
List a few things someone would see: build, face, hair, eyes, marks, scars. Your\n\
description is written from these and your appearance, and you can change it\n\
later with 'describe'. Habits and manner are left out: a photograph can't\n\
show them.\n\
Example: tall, shaved head, scar through left eyebrow, crooked nose\n\n\
Type your facts, {G}skip{/} to let your appearance speak for itself, or {G}back{/}: ";

const CANCEL_HINT: &str = "Type {G}cancel{/} to stop without creating the character. Where you write your\n\
own text, 'cancel' is taken as part of it.\n";

impl Draft {
    pub fn new(name: impl Into<String>) -> Self {
        Draft {
            name:       name.into(),
            profession: None,
            picks:      vec![],
            step:       Step::Appearance,
            appearance: Appearance::random(&mut rand::thread_rng()),
            stats:      None,
            facts:      None,
            ai_description: false,
            description: None,
            writing:    None,
            description_note: None,
            unsent:     None,
            in_flight:  None,
            requests:   0,
            request_base: NEXT_DRAFT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32,
        }
    }

    pub fn screen(&self, cfg: &CreationConfig, stats: &StatsConfig, registry: &ObjectRegistry) -> String {
        let title = match self.step {
            Step::Appearance | Step::AppearanceField(_) => "Appearance",
            Step::Profession                            => "Profession",
            Step::Stats                                 => "Stats",
            Step::Items | Step::Describe(_)             => "Personal items",
            Step::Facts                                 => "What others notice",
            Step::Description                           => "Description",
            Step::Confirm                               => "Summary",
        };
        format!("{}{}", step_rule(title), self.step_screen(cfg, stats, registry))
    }

    fn step_screen(&self, cfg: &CreationConfig, stats: &StatsConfig, registry: &ObjectRegistry) -> String {
        match self.step {
            Step::Appearance  => appearance_menu(&self.appearance),
            Step::AppearanceField(f) => Appearance::field_prompt(f),
            Step::Profession  => profession_menu(cfg),
            Step::Stats       => {
                let sheet = self.stats.clone().unwrap_or_else(|| PointBuy::new(stats));
                format!("{}Type a stat and a score ({{G}}str 14{{/}}), {{G}}suggested{{/}}, {{G}}reset{{/}}, \
                         {{G}}done{{/}} or {{G}}back{{/}}: ",
                    sheet.screen(stats, self.profession_id(cfg)))
            }
            Step::Items       => item_menu(cfg, &self.picks),
            Step::Describe(i) => describe_prompt(cfg, &self.picks[i]),
            Step::Facts       => FACTS_PROMPT.to_string(),
            Step::Description => self.description_screen(),
            Step::Confirm     => self.summary(cfg, stats, registry),
        }
    }

    fn profession_id<'a>(&self, cfg: &'a CreationConfig) -> Option<&'a str> {
        self.profession.map(|n| cfg.professions[n].id.as_str())
    }

    /// Whether the player is writing a free-text answer, where words such as
    /// 'cancel' and 'quit' are part of the answer rather than commands. A
    /// question with a list of choices is not free text.
    pub fn is_writing(&self, cfg: &CreationConfig) -> bool {
        if matches!(self.step, Step::AppearanceField(Field::Feature) | Step::Facts) {
            return true;
        }
        let Step::Describe(i) = self.step else { return false };
        let has_choices = self.picks.get(i)
            .and_then(|p| cfg.personal_items.get(p.item))
            .and_then(|item| item.prompt.as_ref())
            .is_some_and(|p| !p.choices.is_empty());
        !has_choices
    }

    pub fn input(&mut self, input: &str, cfg: &CreationConfig, stats: &StatsConfig, registry: &ObjectRegistry) -> Outcome {
        let input = input.trim();
        if input.eq_ignore_ascii_case("cancel") && !self.is_writing(cfg) {
            return Outcome::Cancel;
        }
        let note = match self.step.clone() {
            Step::Appearance  => self.choose_appearance(input),
            Step::AppearanceField(f) => self.set_appearance(f, input),
            Step::Profession  => self.choose_profession(input, cfg, stats, registry),
            Step::Stats       => self.choose_stats(input, cfg, stats),
            Step::Items       => self.choose_items(input, cfg),
            Step::Describe(i) => self.describe(i, input, cfg),
            Step::Facts       => self.choose_facts(input, cfg),
            Step::Description => self.choose_description(input),
            Step::Confirm     => match input.to_lowercase().as_str() {
                "yes" | "y" => return Outcome::Finish,
                "back"      => {
                    self.step = if self.ai_description { Step::Description } else { Step::Facts };
                    String::new()
                }
                "restart"   => {
                    let kept = (self.appearance.clone(), self.ai_description, self.requests, self.request_base, self.in_flight);
                    *self = Draft::new(self.name.clone());
                    (self.appearance, self.ai_description, self.requests, self.request_base, self.in_flight) = kept;
                    String::new()
                }
                _ => "{R}Type 'yes' to create this character, 'back' to change it, or 'restart'.{/}\n".to_string(),
            },
        };
        // The screen's rules bring their own blank lines, so a note's trailing ones would add more.
        let note = if note.is_empty() { note } else { format!("{}\n", note.trim_end_matches('\n')) };
        Outcome::Continue(format!("{note}{}", self.screen(cfg, stats, registry)))
    }

    fn choose_appearance(&mut self, input: &str) -> String {
        let lower = input.to_lowercase();
        match lower.as_str() {
            "done"   => {
                self.step = Step::Profession;
                return String::new();
            }
            "random" => {
                self.appearance = Appearance::random(&mut rand::thread_rng());
                return String::new();
            }
            _ => {}
        }
        let (number, rest) = lower.split_once(char::is_whitespace).unwrap_or((&lower, ""));
        let Some(n) = pick_number(number, FIELDS.len()) else {
            return format!("{{R}}Type a number from 1 to {}, random, or done.{{/}}\n\n", FIELDS.len());
        };
        let field = FIELDS[n];
        if rest.trim().is_empty() {
            self.step = Step::AppearanceField(field);
            return String::new();
        }
        let value = input.split_once(char::is_whitespace).map_or("", |(_, v)| v);
        match self.appearance.set(field, value) {
            Ok(())  => String::new(),
            Err(e)  => {
                // Show the choices rather than make the player guess them.
                self.step = Step::AppearanceField(field);
                format!("{{R}}{e}{{/}}\n\n")
            }
        }
    }

    fn set_appearance(&mut self, field: Field, input: &str) -> String {
        if input.eq_ignore_ascii_case("back") {
            self.step = Step::Appearance;
            return String::new();
        }
        match self.appearance.set(field, input) {
            Ok(()) => {
                self.step = Step::Appearance;
                String::new()
            }
            Err(e) => format!("{{R}}{e}{{/}}\n\n"),
        }
    }

    fn choose_profession(&mut self, input: &str, cfg: &CreationConfig, stats: &StatsConfig, registry: &ObjectRegistry) -> String {
        let lower = input.to_lowercase();
        if lower == "back" {
            self.step = Step::Appearance;
            return String::new();
        }
        if let Some(rest) = lower.strip_prefix("info") {
            return match pick_number(rest.trim(), cfg.professions.len()) {
                Some(n) => profession_info(&cfg.professions[n], registry),
                None    => format!("{{R}}Type 'info' and a number from 1 to {}.{{/}}\n\n", cfg.professions.len()),
            };
        }
        let found = pick_number(&lower, cfg.professions.len()).or_else(|| {
            let matches: Vec<usize> = cfg.professions.iter().enumerate()
                .filter(|(_, p)| !lower.is_empty()
                    && (p.id.starts_with(&lower) || p.name.to_lowercase().starts_with(&lower)))
                .map(|(i, _)| i)
                .collect();
            (matches.len() == 1).then(|| matches[0])
        });
        match found {
            Some(n) => {
                self.profession = Some(n);
                self.stats.get_or_insert_with(|| PointBuy::new(stats));
                self.step = Step::Stats;
                format!("{{G}}Profession: {}.{{/}}\n\n", cfg.professions[n].name)
            }
            None => format!("{{R}}'{}' is not one of the choices.{{/}}\n\n", escape_player_text(input)),
        }
    }

    fn choose_stats(&mut self, input: &str, cfg: &CreationConfig, stats: &StatsConfig) -> String {
        let profession = self.profession_id(cfg);
        let sheet = self.stats.get_or_insert_with(|| PointBuy::new(stats));
        match sheet.input(input, stats, profession) {
            SheetResult::Continue(note) => note,
            SheetResult::Back => {
                self.step = Step::Profession;
                String::new()
            }
            SheetResult::Done => {
                self.step = Step::Items;
                "{G}Stats chosen.{/}\n\n".to_string()
            }
        }
    }

    fn choose_items(&mut self, input: &str, cfg: &CreationConfig) -> String {
        let lower = input.to_lowercase();
        let total = cfg.personal_items.len();
        if lower == "back" {
            self.picks.clear();
            self.step = Step::Stats;
            return String::new();
        }
        if lower == "clear" {
            self.picks.clear();
            return String::new();
        }
        if let Some(rest) = lower.strip_prefix("info") {
            return match pick_number(rest.trim(), total) {
                Some(n) => {
                    let item = &cfg.personal_items[n];
                    format!("{{W}}{}{{/}}: {}\n\n", item.label, item.blurb)
                }
                None => format!("{{R}}Type 'info' and a number from 1 to {total}.{{/}}\n\n"),
            };
        }
        let mut notes = String::new();
        let words: Vec<&str> = lower.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            return String::new();
        }
        for word in words {
            let Some(n) = pick_number(word, total) else {
                notes.push_str(&format!("{{R}}'{}' is not an item number.{{/}}\n", escape_player_text(word)));
                continue;
            };
            if let Some(pos) = self.picks.iter().position(|p| p.item == n) {
                self.picks.remove(pos);
                notes.push_str(&format!("{{y}}Removed {}.{{/}}\n", cfg.personal_items[n].label));
            } else if self.picks.len() >= cfg.personal_item_count {
                notes.push_str(&format!("{{R}}You already have {} items; {} was not added.{{/}}\n",
                    cfg.personal_item_count, cfg.personal_items[n].label));
            } else {
                self.picks.push(Pick { item: n, answer: None });
            }
        }
        if self.picks.len() == cfg.personal_item_count {
            self.step = self.next_question(0, cfg);
        }
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes
    }

    fn describe(&mut self, index: usize, input: &str, cfg: &CreationConfig) -> String {
        if input.eq_ignore_ascii_case("back") {
            for p in &mut self.picks {
                p.answer = None;
            }
            self.picks.pop();
            self.step = Step::Items;
            return String::new();
        }
        let printable: String = input.chars().filter(|c| !c.is_control()).collect();
        let input = printable.trim();
        let item = &cfg.personal_items[self.picks[index].item];
        if let Some(prompt) = item.prompt.as_ref().filter(|p| !p.choices.is_empty()) {
            let Some(choice) = prompt.choose(input) else {
                return format!("{{R}}Choose a number from 1 to {}.{{/}}\n\n", prompt.choices.len());
            };
            self.picks[index].answer = Some(choice.id.clone());
            self.step = self.next_question(index + 1, cfg);
            return String::new();
        }
        let limit = match item.prompt.as_ref().map(|p| p.sets) {
            Some(PromptSets::Name) => MAX_NAME,
            _                      => MAX_DESCRIPTION,
        };
        let answer = if input.eq_ignore_ascii_case("skip") {
            None
        } else if input.is_empty() {
            return "{R}Write a few words, or type 'skip' to leave it plain.{/}\n\n".to_string();
        } else if input.chars().count() > limit {
            return format!("{{R}}That is {} characters; the limit is {limit}.{{/}}\n\n", input.chars().count());
        } else {
            Some(input.to_string())
        };
        self.picks[index].answer = answer;
        self.step = self.next_question(index + 1, cfg);
        String::new()
    }

    /// The first pick from `from` on that has a question, or the facts.
    fn next_question(&self, from: usize, cfg: &CreationConfig) -> Step {
        (from..self.picks.len())
            .find(|&i| cfg.personal_items[self.picks[i].item].prompt.is_some())
            .map_or(Step::Facts, Step::Describe)
    }

    fn choose_facts(&mut self, input: &str, cfg: &CreationConfig) -> String {
        let printable: String = input.chars().filter(|c| !c.is_control()).collect();
        let input = printable.trim();
        if input.eq_ignore_ascii_case("back") {
            let last_question = (0..self.picks.len()).rev()
                .find(|&i| cfg.personal_items[self.picks[i].item].prompt.is_some());
            self.step = match last_question {
                Some(i) => Step::Describe(i),
                None => {
                    self.picks.pop();
                    Step::Items
                }
            };
            return String::new();
        }
        if input.eq_ignore_ascii_case("skip") {
            self.facts = None;
        } else if input.is_empty() {
            return "{R}Write a few things others notice, or type 'skip'.{/}\n\n".to_string();
        } else if input.chars().count() > MAX_FACTS_CHARS {
            return format!("{{R}}That is {} characters; the limit is {MAX_FACTS_CHARS}.{{/}}\n\n", input.chars().count());
        } else {
            self.facts = Some(input.to_string());
        }
        if self.ai_description {
            self.description = None;
            self.step = Step::Description;
            self.begin_description();
        } else {
            self.step = Step::Confirm;
        }
        String::new()
    }

    fn choose_description(&mut self, input: &str) -> String {
        match input.to_lowercase().as_str() {
            "back" => {
                self.writing = None;
                self.unsent = None;
                self.step = Step::Facts;
            }
            "skip" => {
                self.writing = None;
                self.unsent = None;
                self.description = None;
                self.description_note = None;
                self.step = Step::Confirm;
            }
            _ if self.writing.is_some() => return "{y}Your description is still being written.{/}\n\n".to_string(),
            "accept" | "yes" if self.description.is_some() => {
                self.description_note = None;
                self.step = Step::Confirm;
            }
            "retry" => self.begin_description(),
            _ => return "{R}Type accept, retry, back or skip.{/}\n\n".to_string(),
        }
        String::new()
    }

    pub fn enable_ai_description(&mut self) {
        self.ai_description = true;
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The prompt asks the model to avoid the name, so a description usually
    /// survives a rename; one that slipped the old name in does not.
    pub fn rename(&mut self, name: String) {
        let old = self.name.to_lowercase();
        if self.description.as_deref().is_some_and(|d| d.to_lowercase().contains(&old)) {
            self.description = None;
        }
        self.name = name;
    }

    fn begin_description(&mut self) {
        self.requests += 1;
        self.writing = Some(self.request_base + u64::from(self.requests));
        self.unsent = self.writing;
        self.description_note = None;
    }

    /// The request the player just asked for, for the server to send: its
    /// number, which the reply must bring back.
    pub fn take_description_request(&mut self) -> Option<u64> {
        if self.in_flight.is_some() {
            return None;
        }
        self.in_flight = self.unsent.take();
        self.in_flight
    }

    /// Notes that the answer to `request` came back, used or not, so the next
    /// request may go out.
    pub fn reply_arrived(&mut self, request: u64) {
        if self.in_flight == Some(request) {
            self.in_flight = None;
        }
    }

    /// Takes the answer to `request`: the description, or a note for the player
    /// on why there is none. False if the player has moved on and it was dropped.
    pub fn description_reply(&mut self, request: u64, result: Result<String, String>) -> bool {
        self.reply_arrived(request);
        if self.writing != Some(request) || self.step != Step::Description {
            return false;
        }
        self.writing = None;
        match result {
            Ok(text) => self.description = Some(text),
            Err(note) => self.description_note = Some(note),
        }
        true
    }

    /// The prompt for the description, from everything chosen so far.
    pub fn description_prompt(&self, cfg: &CreationConfig, registry: &ObjectRegistry) -> (String, String) {
        let profession = self.profession.map(|n| cfg.professions[n].name.as_str());
        let personal: Vec<&str> = self.picks.iter().map(|p| cfg.personal_items[p.item].template_id.as_str()).collect();
        let mut items: Vec<String> = build_locker(self, "", cfg, registry).iter()
            .filter(|o| personal.contains(&o.template_id.as_str()))
            .map(|o| crate::color::colorize(o.short(registry), false))
            .collect();
        items.dedup();
        crate::ai::initial_prompt(&self.name, profession, &items, Some(&self.appearance.prompt_lines()),
                                  self.facts.as_deref())
    }

    fn description_screen(&self) -> String {
        let mut out = banner("Your description");
        if self.writing.is_some() {
            out.push_str("Writing your description from your appearance, profession and facts...\n\
                It appears here in a moment. Meanwhile, {G}back{/} changes your facts and {G}skip{/}\n\
                leaves it to be written when you arrive.\n");
            return out;
        }
        if let Some(note) = &self.description_note {
            out.push_str(&format!("{{R}}{note}{{/}}\n\n"));
        }
        if let Some(text) = &self.description {
            out.push_str(&format!("This is what others see when they look at you:\n\n{}\n\
                Type {{G}}accept{{/}} to use it, {{G}}retry{{/}} for another version, {{G}}back{{/}} to change your\n\
                facts, or {{G}}skip{{/}} to have one written when you arrive: ",
                crate::help::wrap(&escape_player_text(text), "  ", "  ")));
        } else {
            out.push_str("Type {G}retry{/} to try again, {G}back{/} to change your facts, or {G}skip{/} to have\n\
                one written when you arrive: ");
        }
        out
    }

    fn summary(&self, cfg: &CreationConfig, stats: &StatsConfig, registry: &ObjectRegistry) -> String {
        let Some(prof) = self.profession.map(|n| &cfg.professions[n]) else {
            return String::new();
        };
        let scores = self.stats.as_ref().map_or(String::new(), |sheet| {
            let final_scores = stats.with_bonus(Some(&prof.id), &sheet.bought);
            Ability::ALL.iter().map(|&a| format!("{} {}", a.short(), final_scores.get(a))).collect::<Vec<_>>().join("  ")
        });
        let mut out = format!("{}{{C}}Profession:{{/}} {{W}}{}{{/}}\n{{C}}Stats:{{/}}      {}\n{{C}}Skills:{{/}}     {}\n\n{{C}}Appearance:{{/}}\n{}\n{{C}}Locker kit:{{/}}\n",
            banner(&escape_player_text(&self.name)), prof.name, scores, prof.skills, self.appearance.sheet());
        for k in &prof.kit {
            out.push_str(&format!("  {}\n", kit_line(registry, &k.template_id, k.quantity)));
        }
        out.push_str("\n{C}Personal items:{/}\n");
        for p in &self.picks {
            let item = &cfg.personal_items[p.item];
            match &p.answer {
                Some(a) => {
                    let text = item.prompt.as_ref().map_or(a.as_str(), |p| p.answer_text(a));
                    out.push_str(&format!("  {{W}}{}{{/}} — {}\n", item.label, escape_player_text(text)));
                }
                None    => out.push_str(&format!("  {{W}}{}{{/}}\n", item.label)),
            }
        }
        let facts = self.facts.as_deref().map_or("(none: written from your appearance)".to_string(), escape_player_text);
        out.push_str(&format!("\n{{C}}Others notice:{{/}} {facts}\n"));
        let description = self.description.as_deref().map_or("(written when you arrive)".to_string(), escape_player_text);
        out.push_str(&format!("\n{{C}}Description:{{/}}\n{}", crate::help::wrap(&description, "  ", "  ")));
        let back = if self.ai_description { "the description" } else { "what others notice" };
        out.push_str(&format!("\nType {{G}}yes{{/}} to create this character, {{G}}back{{/}} to change {back},\n\
            or {{G}}restart{{/}} to choose again: "));
        out
    }
}

fn pick_number(word: &str, count: usize) -> Option<usize> {
    word.parse::<usize>().ok().filter(|&n| n >= 1 && n <= count).map(|n| n - 1)
}

fn kit_line(registry: &ObjectRegistry, template_id: &str, quantity: u32) -> String {
    let short = registry.get(template_id).map_or(template_id, |t| t.short.as_str());
    if quantity > 1 { format!("{short} x{quantity}") } else { short.to_string() }
}

/// A block of rules naming the step, with space around it, so each screen
/// stands apart from the one before it.
fn step_rule(title: &str) -> String {
    let fill = 74usize.saturating_sub(title.chars().count());
    let full = "─".repeat(78);
    format!("\n\n{{C}}{full}\n── {{W}}{title}{{C}} {}\n{full}{{/}}\n\n", "─".repeat(fill))
}

fn banner(title: &str) -> String {
    format!("{{C}}=== {{W}}{title}{{C}} ==={{/}}\n")
}

fn appearance_menu(appearance: &Appearance) -> String {
    let mut out = banner("What do you look like?");
    out.push_str("These are filled in at random. Change anything you like; your description is\n\
                  written from them.\n\n");
    out.push_str(&appearance.sheet());
    out.push('\n');
    out.push_str(CANCEL_HINT);
    out.push_str("Type a {G}number{/} to change a line (or a number and a choice, e.g. {G}2 34{/}),\n\
                  {G}random{/} to roll again, or {G}done{/}: ");
    out
}

fn profession_menu(cfg: &CreationConfig) -> String {
    let mut out = banner("What did you do on Earth?");
    for (i, p) in cfg.professions.iter().enumerate() {
        out.push_str(&format!("  {{Y}}{:>2}.{{/}} {{W}}{:<26}{{/}}{}\n", i + 1, p.name, p.blurb));
    }
    out.push_str("\nYour profession sets your starting skills and the kit waiting in your locker.\n\
                  It does not limit what you become.\n");
    out.push_str(CANCEL_HINT);
    out.push_str("Type a {G}number{/} to choose, {G}info <number>{/} for skills and kit,\n\
                  or {G}back{/} to change your appearance: ");
    out
}

fn profession_info(p: &Profession, registry: &ObjectRegistry) -> String {
    let kit: Vec<String> = p.kit.iter().map(|k| kit_line(registry, &k.template_id, k.quantity)).collect();
    format!("{{W}}{}{{/}}\n  {}\n  {{C}}Skills:{{/}} {}\n  {{C}}Locker kit:{{/}} {}\n\n",
        p.name, p.blurb, p.skills, kit.join(", "))
}

fn item_menu(cfg: &CreationConfig, picks: &[Pick]) -> String {
    let mut out = banner(&format!("What did you bring? Choose {}", cfg.personal_item_count));
    out.push_str("Earth goods, irreplaceable: nothing on this planet makes more.\n");
    // Labels are padded inside their color tags so the tags don't upset the columns.
    let entries: Vec<String> = cfg.personal_items.iter().enumerate().map(|(i, item)| {
        let (mark, color) = if picks.iter().any(|p| p.item == i) { ('*', 'G') } else { (' ', 'W') };
        format!("{{G}}{mark}{{/}}{{Y}}{:>2}.{{/}} {{{color}}}{:<30}{{/}}", i + 1, item.label)
    }).collect();
    let half = entries.len().div_ceil(2);
    for row in 0..half {
        let right = entries.get(row + half).map_or("", String::as_str);
        out.push_str(&format!("  {}{}\n", entries[row], right));
    }
    let chosen: Vec<&str> = picks.iter().map(|p| cfg.personal_items[p.item].label.as_str()).collect();
    out.push_str(&format!("\n{{C}}Chosen ({}/{}):{{/}} {}\n", picks.len(), cfg.personal_item_count,
        if chosen.is_empty() { "none yet".to_string() } else { format!("{{G}}{}{{/}}", chosen.join(", ")) }));
    out.push_str("Type {G}numbers{/} to add or remove items (e.g. 1 7 19), {G}info <number>{/},\n\
                  {G}clear{/} to start over, or {G}back{/} for professions: ");
    out
}

fn describe_prompt(cfg: &CreationConfig, pick: &Pick) -> String {
    let item = &cfg.personal_items[pick.item];
    let question = item.prompt.as_ref().map_or("", |p| p.question.as_str());
    if let Some(prompt) = item.prompt.as_ref().filter(|p| !p.choices.is_empty()) {
        let mut out = format!("{{W}}{}{{/}}: {{Y}}{}{{/}}\n", item.label, question);
        let entries: Vec<String> = prompt.choices.iter().enumerate()
            .map(|(i, c)| format!("{{Y}}{:>2}.{{/}} {:<30}", i + 1, c.label))
            .collect();
        let half = entries.len().div_ceil(2);
        for row in 0..half {
            out.push_str(&format!("  {}{}\n", entries[row], entries.get(row + half).map_or("", String::as_str)));
        }
        out.push_str("Type a {G}number{/}, or {G}back{/} to change your items: ");
        return out;
    }
    format!("{{W}}{}{{/}}: {{Y}}{}{{/}}\n(Or {{G}}skip{{/}} to leave it plain, or {{G}}back{{/}} to change your items.) ",
        item.label, question)
}

/// Stable across builds, unlike std's hasher, so a character keeps its locker number.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

pub fn locker_number(character_id: &str) -> String {
    const NATO: [&str; 8] = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel"];
    let h = fnv(character_id);
    format!("{}-{}-{}", h % 9 + 1, NATO[(h / 9 % 8) as usize], h / 72 % 40 + 1)
}

pub fn corporate_id(character_id: &str) -> String {
    format!("CL-{:06}", fnv(character_id) % 1_000_000)
}

/// `quantity` of a template: one stack when it stacks, otherwise separate items.
fn instances(registry: &ObjectRegistry, template_id: &str, quantity: u32) -> Vec<ObjectInstance> {
    let stacks = registry.get(template_id).is_some_and(|t| t.is_stackable());
    if stacks {
        vec![ObjectInstance::new_stack(template_id, quantity)]
    } else {
        (0..quantity).map(|_| ObjectInstance::new(template_id)).collect()
    }
}

pub fn build_locker(draft: &Draft, character_id: &str, cfg: &CreationConfig, registry: &ObjectRegistry) -> Vec<ObjectInstance> {
    let mut locker = Vec::new();
    let prof = draft.profession.map(|n| &cfg.professions[n]);

    let mut record = ObjectInstance::new(TRANSIT_RECORD);
    let base = registry.get(TRANSIT_RECORD).map_or("", |t| t.description.as_str());
    record.custom_desc = Some(format!(
        "{base}\n  NAME: {}\n  PROFESSION: {}\n  CORPORATE ID: {}\n  LOCKER: {}, Cargo Bay 3\n\
         A note is printed at the bottom: '{}'",
        escape_player_text(&draft.name),
        prof.map_or("Unrecorded", |p| p.name.as_str()),
        corporate_id(character_id),
        locker_number(character_id),
        prof.map_or("Report to The Receiving for intake processing.", |p| p.arrival_note.as_str()),
    ));
    locker.push(record);
    locker.push(ObjectInstance::new(SURVIVAL_GUIDE));
    for k in &cfg.every_locker {
        locker.extend(instances(registry, &k.template_id, k.quantity));
    }

    if let Some(prof) = prof {
        for k in &prof.kit {
            locker.extend(instances(registry, &k.template_id, k.quantity));
        }
    }
    for pick in &draft.picks {
        let item = &cfg.personal_items[pick.item];
        let mut objs = instances(registry, &item.template_id, item.quantity);
        if let (Some(answer), Some(prompt)) = (&pick.answer, &item.prompt) {
            if let Some(key) = &prompt.property {
                for obj in &mut objs {
                    obj.properties.insert(key.clone(), answer.clone());
                }
            }
            let answer = escape_player_text(prompt.answer_text(answer));
            for obj in &mut objs {
                match prompt.sets {
                    PromptSets::Name => {
                        let format = prompt.name_format.as_deref().unwrap_or("{}");
                        obj.custom_name = Some(format.replacen("{}", &answer, 1));
                    }
                    PromptSets::Description => {
                        let base = registry.get(&item.template_id).map_or("", |t| t.description.as_str());
                        obj.custom_desc = Some(format!("{base} {answer}"));
                    }
                }
            }
        }
        locker.extend(objs);
    }
    locker
}

pub fn starting_equipment(cfg: &CreationConfig, registry: &ObjectRegistry) -> Equipment {
    let mut worn = Equipment::default();
    for id in &cfg.worn_at_start {
        if let Some(slot) = registry.get(id).and_then(|t| t.equip_slot).and_then(|s| worn.free_position(s)) {
            *worn.slot_mut(slot) = Some(ObjectInstance::new(id.as_str()));
        }
    }
    worn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ObjectTemplate;

    fn template(id: &str, stackable: bool) -> ObjectTemplate {
        let flags = if stackable { r#"["STACKABLE"]"# } else { "[]" };
        serde_json::from_str(&format!(
            r#"{{"id":"{id}","names":["{id}"],"short":"a {id}","room_look":"","description":"The {id}.",
                "category":"tool","flags":{flags}}}"#)).unwrap()
    }

    fn registry() -> ObjectRegistry {
        let mut r = ObjectRegistry::default();
        for (id, stack) in [(TRANSIT_RECORD, false), (SURVIVAL_GUIDE, false), ("rifle", false),
                            ("ration", false), ("chip", true), ("photo", false), ("book", false), ("charm", false)] {
            r.insert(id.to_string(), template(id, stack));
        }
        r
    }

    fn at_profession(name: &str) -> Draft {
        let mut d = Draft::new(name);
        d.step = Step::Profession;
        d
    }

    fn config() -> CreationConfig {
        serde_json::from_str(r#"{
            "personal_item_count": 2,
            "professions": [
                {"id":"military","name":"Military / Security","blurb":"Soldier.","skills":"Weapons",
                 "kit":[{"template_id":"rifle"},{"template_id":"ration","quantity":3}],
                 "arrival_note":"Report to Okafor.","locker_note":"Regulation order."},
                {"id":"trade","name":"Trade / Commerce","blurb":"Merchant.","skills":"Barter",
                 "kit":[{"template_id":"chip","quantity":50}],
                 "arrival_note":"Register in Building 4.","locker_note":"Packed tight."}
            ],
            "personal_items": [
                {"id":"photo","group":"Personal","label":"Family photograph","blurb":"A print.",
                 "template_id":"photo","prompt":{"question":"Describe it:"}},
                {"id":"book","group":"Personal","label":"Paper book","blurb":"Paper.","template_id":"book",
                 "prompt":{"question":"Title?","sets":"name","name_format":"a paper copy of '{}'"}},
                {"id":"charm","group":"Personal","label":"Lucky charm","blurb":"A rock.","template_id":"charm"},
                {"id":"chip","group":"Technology","label":"Knowledge chip","blurb":"A field.","template_id":"chip",
                 "prompt":{"question":"Which field?","sets":"name","name_format":"a knowledge chip ({})",
                           "property":"field","choices":[{"id":"medicine","label":"Medicine"},
                                                         {"id":"biology","label":"Biology"},
                                                         {"id":"botany","label":"Botany"}]}}
            ]
        }"#).unwrap()
    }

    fn run(draft: &mut Draft, inputs: &[&str]) -> String {
        let (cfg, reg) = (config(), registry());
        let mut last = String::new();
        for i in inputs {
            last = match draft.input(i, &cfg, &crate::stats::test_support::config(), &reg) {
                Outcome::Continue(t) => t,
                Outcome::Finish      => "FINISH".to_string(),
                Outcome::Cancel      => "CANCEL".to_string(),
            };
        }
        last
    }

    #[test]
    fn shipped_config_is_valid_against_the_shipped_world() {
        let world = crate::world::loader::load_world(Path::new("data")).unwrap();
        let cfg = CreationConfig::load(Path::new("data/world/creation.json")).unwrap();
        assert_eq!(cfg.validate(&world.object_registry), Vec::<String>::new());
        assert_eq!(cfg.professions.len(), 11);
    }

    #[test]
    fn validate_reports_unknown_templates_and_bad_counts() {
        let mut cfg = config();
        cfg.personal_item_count = 9;
        cfg.professions[0].kit[0].template_id = "nothing".into();
        let errors = cfg.validate(&registry());
        assert!(errors.iter().any(|e| e.contains("unknown template 'nothing'")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("personal_item_count 9")), "{errors:?}");
    }

    #[test]
    fn profession_by_number_or_name() {
        let mut d = at_profession("Ann");
        run(&mut d, &["2"]);
        assert_eq!((d.profession, &d.step), (Some(1), &Step::Stats));
        let mut d = at_profession("Ann");
        run(&mut d, &["mil"]);
        assert_eq!(d.profession, Some(0));
    }

    #[test]
    fn unknown_profession_is_refused() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["9"]);
        assert!(out.contains("not one of the choices"), "{out}");
        assert_eq!(d.step, Step::Profession);
    }

    #[test]
    fn profession_info_shows_the_kit_without_choosing() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["info 1"]);
        assert!(out.contains("a rifle, a ration x3"), "{out}");
        assert_eq!(d.step, Step::Profession);
    }

    #[test]
    fn items_toggle_and_stop_at_the_limit() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3", "3", "1 2 3"]);
        assert!(out.contains("Lucky charm was not added"), "{out}");
        assert_eq!(d.picks.iter().map(|p| p.item).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(d.step, Step::Describe(0));
    }

    #[test]
    fn bad_item_number_is_reported() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "7 x"]);
        assert!(out.contains("'7' is not an item number") && out.contains("'x' is not"), "{out}");
        assert!(d.picks.is_empty());
    }

    #[test]
    fn questions_are_asked_only_for_items_that_have_them() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3 2"]);
        assert_eq!(d.step, Step::Describe(1), "the charm (pick 0) has no question");
        assert!(out.contains("Title?"), "{out}");
        let out = run(&mut d, &["skip", "skip"]);
        assert_eq!(d.step, Step::Confirm);
        assert!(out.contains("Lucky charm{/}\n") && out.contains("Paper book{/}\n"), "{out}");
    }

    #[test]
    fn empty_or_long_answers_are_refused() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "1 3"]);
        assert!(run(&mut d, &[""]).contains("Write a few words"));
        assert!(run(&mut d, &[&"x".repeat(301)]).contains("limit is 300"));
        assert_eq!(d.step, Step::Describe(0));
    }

    #[test]
    fn creation_starts_with_the_appearance_sheet() {
        let mut d = Draft::new("Ann");
        assert_eq!(d.step, Step::Appearance);
        let screen = d.screen(&config(), &crate::stats::test_support::config(), &registry());
        assert!(screen.contains("What do you look like?") && screen.contains("9."), "{screen}");
        run(&mut d, &["1"]);
        assert_eq!(d.step, Step::AppearanceField(Field::Sex));
        run(&mut d, &["2"]);
        assert_eq!((d.step.clone(), d.appearance.sex.as_str()), (Step::Appearance, "male"));
        run(&mut d, &["2 41", "4 stocky"]);
        assert_eq!((d.appearance.age, d.appearance.build.as_str()), (41, "stocky"));
        run(&mut d, &["done"]);
        assert_eq!(d.step, Step::Profession);
        run(&mut d, &["back"]);
        assert_eq!(d.step, Step::Appearance);
    }

    #[test]
    fn a_bad_appearance_value_stays_on_the_question() {
        let mut d = Draft::new("Ann");
        assert!(run(&mut d, &["2", "12"]).contains("from 18 to 80"));
        assert_eq!(d.step, Step::AppearanceField(Field::Age));
        run(&mut d, &["back"]);
        assert_eq!(d.step, Step::Appearance);
        assert!(run(&mut d, &["42"]).contains("number from 1 to 9"));
        let out = run(&mut d, &["1 robot"]);
        assert!(out.contains("'robot' isn't one of the choices for sex") && out.contains("they/them"), "{out}");
        assert_eq!(d.step, Step::AppearanceField(Field::Sex), "the choices are shown");
        run(&mut d, &["back", "4 Muscular", "3 towering"]);
        assert_eq!((d.step.clone(), d.appearance.build.as_str(), d.appearance.height.as_str()),
            (Step::Appearance, "muscular", "towering"));
    }

    #[test]
    fn the_feature_is_free_text_where_cancel_is_part_of_the_answer() {
        let mut d = Draft::new("Ann");
        run(&mut d, &["9"]);
        assert!(d.is_writing(&config()));
        run(&mut d, &["Missing Two Fingers"]);
        assert_eq!(d.appearance.feature.as_deref(), Some("Missing Two Fingers"));
        assert!(!d.is_writing(&config()));
        assert_eq!(run(&mut d, &["cancel"]), "CANCEL");
    }

    #[test]
    fn the_summary_shows_the_appearance() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3 1", "skip", "skip"]);
        assert!(out.contains("Appearance:") && out.contains("Hair colour"), "{out}");
    }

    #[test]
    fn confirm_finishes_and_restart_starts_over() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 1", "skip", "skip"]);
        assert_eq!(d.step, Step::Confirm);
        assert_eq!(run(&mut d.clone(), &["yes"]), "FINISH");
        let looks = d.appearance.clone();
        run(&mut d, &["restart"]);
        assert_eq!((d.step.clone(), d.profession, d.picks.len()), (Step::Appearance, None, 0));
        assert_eq!(d.appearance, looks, "the appearance is kept");
    }

    #[test]
    fn a_field_is_chosen_from_the_list_by_number_or_name() {
        for (answer, field) in [("2", "biology"), ("Med", "medicine"), ("botany", "botany")] {
            let mut d = at_profession("Ann");
            run(&mut d, &["1", "suggested", "done", "3 4", answer]);
            assert_eq!(d.picks[1].answer.as_deref(), Some(field), "{answer}");
            assert_eq!(d.step, Step::Facts);
        }
    }

    #[test]
    fn a_field_must_be_one_of_the_choices() {
        let mut d = at_profession("Ann");
        for bad in ["4", "b", "astrology", "skip", ""] {
            let out = run(&mut d, &["1", "suggested", "done", "3 4", bad]);
            assert!(out.contains("Choose a number from 1 to 3"), "{bad}: {out}");
            assert_eq!(d.step, Step::Describe(1), "{bad}");
            d = at_profession("Ann");
        }
    }

    #[test]
    fn cancel_works_on_a_list_of_choices_but_not_in_free_text() {
        let cfg = config();
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 4"]);
        assert!(!d.is_writing(&cfg), "the field list takes a number, not free text");
        assert_eq!(run(&mut d, &["cancel"]), "CANCEL");
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "1 3"]);
        assert!(d.is_writing(&cfg), "the photograph is described freely");
        assert_ne!(run(&mut d, &["cancel"]), "CANCEL", "'cancel' is part of the description");
    }

    #[test]
    fn the_chosen_field_is_stored_on_the_chip_and_named() {
        let (cfg, mut reg) = (config(), registry());
        reg.insert("chip".into(), template("chip", false));
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3 4", "1", "skip"]);
        assert!(out.contains("Knowledge chip{/} — Medicine"), "the summary shows the label: {out}");
        let locker = build_locker(&d, "ann", &cfg, &reg);
        let chip = locker.iter().find(|o| o.template_id == "chip").unwrap();
        assert_eq!(chip.properties.get("field").map(String::as_str), Some("medicine"));
        assert_eq!(chip.custom_name.as_deref(), Some("a knowledge chip (Medicine)"));
    }

    #[test]
    fn choice_ids_must_be_lowercase() {
        let mut cfg = config();
        cfg.personal_items[3].prompt.as_mut().unwrap().choices[0].id = "Medicine".into();
        assert!(cfg.validate(&registry()).iter().any(|e| e.contains("choice id 'Medicine' must be lowercase")));
    }

    #[test]
    fn a_property_without_choices_is_refused() {
        let mut cfg = config();
        cfg.personal_items[1].prompt.as_mut().unwrap().property = Some("title".into());
        assert!(cfg.validate(&registry()).iter().any(|e| e.contains("a property needs a list of choices")));
    }

    #[test]
    fn cancel_works_at_any_step() {
        let mut d = at_profession("Ann");
        assert_eq!(run(&mut d, &["1", "cancel"]), "CANCEL");
    }

    #[test]
    fn cancel_while_answering_is_the_answer() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 2", "Cancel"]);
        assert_eq!(d.step, Step::Facts);
        assert_eq!(d.picks[1].answer.as_deref(), Some("Cancel"));
    }

    #[test]
    fn facts_are_asked_after_the_items_and_shown_in_the_summary() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3 1", "skip"]);
        assert_eq!(d.step, Step::Facts);
        assert!(out.contains("What do others notice"), "{out}");
        assert!(d.is_writing(&config()), "facts are free text, so 'cancel' is an answer");
        let out = run(&mut d, &["tall, {r}shaved head"]);
        assert_eq!(d.step, Step::Confirm);
        assert_eq!(d.facts.as_deref(), Some("tall, {r}shaved head"));
        assert!(out.contains("Others notice:{/} tall, {{r}shaved head"), "escaped in the summary: {out}");
    }

    #[test]
    fn facts_can_be_skipped_and_too_long_or_empty_facts_are_refused() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 1", "skip"]);
        let out = run(&mut d, &["  "]);
        assert!(out.contains("or type 'skip'") && d.step == Step::Facts, "{out}");
        let out = run(&mut d, &[&"x".repeat(MAX_FACTS_CHARS + 1)]);
        assert!(out.contains("the limit is") && d.step == Step::Facts, "{out}");
        let out = run(&mut d, &["SKIP"]);
        assert_eq!((d.step.clone(), d.facts.clone()), (Step::Confirm, None));
        assert!(out.contains("Others notice:{/} (none"), "{out}");
    }

    #[test]
    fn back_from_facts_returns_to_the_last_question_or_the_items() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 2", "Dune", "back"]);
        assert_eq!(d.step, Step::Describe(1));
        let mut cfg = config();
        for item in &mut cfg.personal_items {
            item.prompt = None;
        }
        let (stats, reg) = (crate::stats::test_support::config(), registry());
        let mut d = at_profession("Ann");
        for i in ["1", "suggested", "done", "3 1"] {
            d.input(i, &cfg, &stats, &reg);
        }
        assert_eq!(d.step, Step::Facts, "no questions: straight to the facts");
        d.input("back", &cfg, &stats, &reg);
        assert_eq!((d.step.clone(), d.picks.len()), (Step::Items, 1), "back to the items, last pick undone");
    }

    #[test]
    fn back_from_a_question_returns_to_the_items() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 2", "back"]);
        assert_eq!(d.step, Step::Items);
        assert_eq!(d.picks.len(), 1, "the last pick is undone so the list is open again");
    }

    #[test]
    fn control_characters_alone_are_not_an_answer() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "1 3"]);
        assert!(run(&mut d, &["\x07\x1b"]).contains("Write a few words"));
        run(&mut d, &["Two\x07 kids"]);
        assert_eq!(d.picks[0].answer.as_deref(), Some("Two kids"));
    }

    #[test]
    fn back_returns_to_stats_then_professions() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3", "back"]);
        assert_eq!((d.step.clone(), d.picks.len()), (Step::Stats, 0));
        run(&mut d, &["back"]);
        assert_eq!(d.step, Step::Profession);
        run(&mut d, &["2"]);
        assert_eq!(d.stats.as_ref().unwrap().bought.con, 15, "the bought stats are kept");
    }

    #[test]
    fn stats_step_shows_the_profession_bonus_and_needs_every_point() {
        let mut d = at_profession("Ann");
        let out = crate::color::colorize(&run(&mut d, &["1"]), false);
        assert!(out.contains("Constitution CON      8     +2     10 (+0)"), "{out}");
        assert!(out.contains("Points left: 27") && out.contains("suggested"), "{out}");
        let out = run(&mut d, &["con 15", "done"]);
        assert!(out.contains("18 point(s) to spend"), "{out}");
        assert_eq!(d.step, Step::Stats);
        run(&mut d, &["suggested", "done"]);
        assert_eq!(d.step, Step::Items);
    }

    #[test]
    fn locker_holds_record_guide_kit_and_personal_items() {
        let (cfg, reg) = (config(), registry());
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "1 2", "Two kids {R}on a beach.", "Dune"]);
        let locker = build_locker(&d, "ann", &cfg, &reg);
        let ids: Vec<&str> = locker.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec![TRANSIT_RECORD, SURVIVAL_GUIDE, "rifle", "ration", "ration", "ration", "photo", "book"]);
        let record = locker[0].custom_desc.as_deref().unwrap();
        assert!(record.contains("NAME: Ann") && record.contains("Military / Security")
            && record.contains("Report to Okafor."), "{record}");
        assert_eq!(locker[6].custom_desc.as_deref(), Some("The photo. Two kids {{R}on a beach."));
        assert_eq!(locker[7].custom_name.as_deref(), Some("a paper copy of 'Dune'"));
    }

    #[test]
    fn new_characters_wake_dressed_and_every_locker_gets_the_common_items() {
        let mut reg = registry();
        let mut suit = template("suit", false);
        suit.equip_slot = Some(crate::world::object::EquipSlot::Torso);
        reg.insert("suit".into(), suit);
        let mut cfg = config();
        cfg.worn_at_start = vec!["suit".into()];
        cfg.every_locker = vec![KitItem { template_id: "chip".into(), quantity: 2 }];
        assert!(cfg.validate(&reg).is_empty(), "{:?}", cfg.validate(&reg));
        let worn = starting_equipment(&cfg, &reg);
        assert_eq!(worn.torso.as_ref().map(|o| o.template_id.as_str()), Some("suit"));
        let mut d = at_profession("Bo");
        run(&mut d, &["2", "suggested", "done", "3 1", "skip"]);
        let locker = build_locker(&d, "bo", &cfg, &reg);
        assert!(locker.iter().any(|o| o.template_id == "chip" && o.quantity == 2));
    }

    #[test]
    fn worn_items_must_be_wearable_and_not_share_a_slot() {
        let mut cfg = config();
        cfg.worn_at_start = vec!["rifle".into(), "nothing".into()];
        cfg.every_locker = vec![KitItem { template_id: "chip".into(), quantity: 0 }];
        let errors = cfg.validate(&registry());
        assert!(errors.iter().any(|e| e.contains("every_locker: quantity 0")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("'rifle' cannot be worn")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("unknown template 'nothing'")), "{errors:?}");
    }

    #[test]
    fn every_shipped_profession_packs_something_to_wear() {
        let world = crate::world::loader::load_world(Path::new("data")).unwrap();
        let cfg = CreationConfig::load(Path::new("data/world/creation.json")).unwrap();
        for p in &cfg.professions {
            assert!(p.kit.iter().any(|k| world.object_registry[&k.template_id].equip_slot
                == Some(crate::world::object::EquipSlot::Torso)), "{} has no torso clothing", p.id);
        }
        let worn = starting_equipment(&cfg, &world.object_registry);
        assert!(worn.torso.is_some(), "everyone wakes in the ship suit");
    }

    #[test]
    fn stackable_kit_items_come_as_one_stack() {
        let (cfg, reg) = (config(), registry());
        let mut d = at_profession("Bo");
        run(&mut d, &["2", "suggested", "done", "3 1", "skip"]);
        let locker = build_locker(&d, "bo", &cfg, &reg);
        let chips: Vec<_> = locker.iter().filter(|o| o.template_id == "chip").collect();
        assert_eq!((chips.len(), chips[0].quantity), (1, 50));
    }

    #[test]
    fn menus_line_up_once_colors_are_removed() {
        let (cfg, reg) = (config(), registry());
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "2"]);
        let plain = crate::color::colorize(&d.screen(&cfg, &crate::stats::test_support::config(), &reg), false);
        let rows: Vec<&str> = plain.lines().filter(|l| l.contains(". ")).collect();
        assert_eq!(rows[0], "    1. Family photograph               3. Lucky charm                   ");
        assert_eq!(rows[1].trim_end(), "  * 2. Paper book                      4. Knowledge chip", "a chosen item is starred");
    }

    impl Draft {
        /// The id of this draft's `n`th request.
        fn id(&self, n: u32) -> u64 {
            self.request_base + u64::from(n)
        }
    }

    /// A draft at the Description step, its first request taken.
    fn at_description(facts: &str) -> Draft {
        let mut d = at_profession("Ann");
        d.enable_ai_description();
        run(&mut d, &["1", "suggested", "done", "3 1", "skip", facts]);
        assert_eq!(d.step, Step::Description);
        assert_eq!(d.take_description_request(), Some(d.id(1)));
        d
    }

    fn screen(d: &Draft) -> String {
        d.screen(&config(), &crate::stats::test_support::config(), &registry())
    }

    #[test]
    fn with_ai_the_description_is_written_and_accepted_before_the_summary() {
        let mut d = at_description("wiry");
        assert_eq!(d.take_description_request(), None, "one request per ask");
        assert!(screen(&d).contains("Writing your description"));
        assert!(run(&mut d, &["accept"]).contains("still being written"));
        assert_eq!(d.step, Step::Description);
        assert!(d.description_reply(d.id(1), Ok("A wiry {r}figure.".into())));
        let out = screen(&d);
        assert!(out.contains("  A wiry {{r}figure.") && out.contains("accept"), "escaped and offered: {out}");
        let out = run(&mut d, &["accept"]);
        assert_eq!(d.step, Step::Confirm);
        assert!(out.contains("Description:{/}\n  A wiry {{r}figure."), "{out}");
    }

    #[test]
    fn new_facts_drop_the_old_description_even_if_the_new_one_fails() {
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("A wiry figure.".into()));
        run(&mut d, &["back", "stocky"]);
        d.description_reply(d.id(2), Err("Couldn't.".into()));
        assert!(!screen(&d).contains("A wiry figure"));
        assert!(run(&mut d, &["accept"]).contains("Type accept, retry"), "nothing to accept");
    }

    #[test]
    fn an_old_failure_note_is_not_shown_again_after_accepting() {
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("A figure.".into()));
        run(&mut d, &["retry"]);
        d.description_reply(d.id(2), Err("Couldn't.".into()));
        assert!(screen(&d).contains("Couldn't."), "kept while it matters");
        run(&mut d, &["accept", "back"]);
        assert!(!screen(&d).contains("Couldn't."));
    }

    #[test]
    fn a_new_name_keeps_the_description_unless_it_names_the_old_one() {
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("Ann's look.".into()));
        run(&mut d, &["accept"]);
        d.rename("Anne".into());
        assert_eq!(d.description(), None, "it named the old name");
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("A wiry figure.".into()));
        run(&mut d, &["accept"]);
        d.rename("Anne".into());
        assert_eq!(d.description(), Some("A wiry figure."), "kept: nothing in it depends on the name");
    }

    #[test]
    fn the_summary_back_hint_names_where_back_goes() {
        let mut d = at_profession("Ann");
        let out = run(&mut d, &["1", "suggested", "done", "3 1", "skip", "wiry"]);
        assert!(out.contains("to change what others notice"), "{out}");
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("A figure.".into()));
        assert!(run(&mut d, &["accept"]).contains("to change the description"));
    }

    #[test]
    fn a_new_draft_never_reuses_an_abandoned_drafts_request_numbers() {
        let old = at_description("wiry");
        let mut new = at_description("stocky");
        assert_ne!(old.id(1), new.id(1));
        assert!(!new.description_reply(old.id(1), Ok("A wiry figure.".into())));
        assert!(new.description_reply(new.id(1), Ok("A stocky figure.".into())));
    }

    #[test]
    fn skip_works_while_the_description_is_being_written() {
        let mut d = at_description("wiry");
        run(&mut d, &["skip"]);
        assert_eq!((d.step.clone(), d.description()), (Step::Confirm, None));
        assert!(!d.description_reply(d.id(1), Ok("Late.".into())), "the late reply is dropped");
    }

    #[test]
    fn retry_asks_again_and_a_stale_reply_is_dropped() {
        let mut d = at_description("wiry");
        assert!(d.description_reply(d.id(1), Ok("First.".into())));
        run(&mut d, &["retry"]);
        assert_eq!(d.take_description_request(), Some(d.id(2)));
        assert!(!d.description_reply(d.id(1), Ok("Late.".into())), "an old request's reply");
        assert!(d.description_reply(d.id(2), Ok("Second.".into())));
        assert_eq!(d.description.as_deref(), Some("Second."));
    }

    #[test]
    fn back_changes_the_facts_and_asks_for_a_new_description() {
        let mut d = at_description("wiry");
        run(&mut d, &["back"]);
        assert_eq!(d.step, Step::Facts);
        assert!(!d.description_reply(d.id(1), Ok("Late.".into())), "the player moved on");
        let out = run(&mut d, &["stocky, red beard"]);
        assert!(out.contains("Writing your description"), "the screen says so at once: {out}");
        assert_eq!((d.step.clone(), d.facts.as_deref()), (Step::Description, Some("stocky, red beard")));
        assert_eq!(d.take_description_request(), Some(d.id(2)));
    }

    #[test]
    fn a_failed_description_says_so_and_can_be_retried_or_skipped() {
        let mut d = at_description("wiry");
        assert!(d.description_reply(d.id(1), Err("Your description couldn't be written just now.".into())));
        let out = screen(&d);
        assert!(out.contains("couldn't be written") && out.contains("retry") && !out.contains("accept"), "{out}");
        assert!(run(&mut d, &["accept"]).contains("Type accept, retry"), "nothing to accept");
        let out = run(&mut d, &["skip"]);
        assert_eq!((d.step.clone(), d.description.clone()), (Step::Confirm, None));
        assert!(out.contains("Description:{/}\n  (written when you arrive)"), "{out}");
    }

    #[test]
    fn the_summary_goes_back_to_the_description_and_restart_keeps_the_count() {
        let mut d = at_description("wiry");
        d.description_reply(d.id(1), Ok("A figure.".into()));
        run(&mut d, &["accept", "back"]);
        assert_eq!(d.step, Step::Description);
        run(&mut d, &["accept", "restart"]);
        assert!(d.ai_description, "kept");
        assert_eq!(d.description, None);
        d.begin_description();
        assert_eq!(d.take_description_request(), Some(d.id(2)), "numbers never repeat, so an old reply can't match");
    }

    #[test]
    fn without_ai_the_summary_goes_back_to_the_facts() {
        let mut d = at_profession("Ann");
        run(&mut d, &["1", "suggested", "done", "3 1", "skip", "wiry", "back"]);
        assert_eq!(d.step, Step::Facts);
        assert_eq!(d.take_description_request(), None);
    }

    #[test]
    fn the_description_prompt_has_the_name_items_appearance_and_facts() {
        let d = at_description("wiry, burn scar");
        let (_, user) = d.description_prompt(&config(), &registry());
        assert!(user.contains("Character name: Ann") && user.contains("<facts>\nwiry, burn scar"), "{user}");
        assert!(user.contains("<belongings>") && user.contains("<appearance>"), "{user}");
        assert!(user.contains("Military / Security"), "{user}");
    }

    #[test]
    fn every_step_starts_with_a_rule_naming_it() {
        let mut d = at_profession("Ann");
        d.enable_ai_description();
        let mut seen = vec![];
        for input in ["1", "suggested", "done", "3 1", "skip", "wiry"] {
            let out = crate::color::colorize(&run(&mut d, &[input]), false);
            let rule = out.lines().find(|l| l.starts_with("── ")).unwrap_or_else(|| panic!("no rule: {out}"));
            seen.push(rule.trim_end_matches(['─', ' ']).trim_start_matches("── ").to_string());
        }
        assert_eq!(seen, ["Stats", "Stats", "Personal items", "Personal items", "What others notice", "Description"]);
        let out = crate::color::colorize(&run(&mut at_profession("Ann"), &["1"]), false);
        let full = "─".repeat(78);
        assert!(out.contains(&format!(".\n\n\n{full}\n── Stats ")), "two blank lines between a note and the rules: {out:?}");
        assert!(out.contains(&format!("\n{full}\n\n")), "a blank line after the rules");
    }

    #[test]
    fn shipped_menus_fit_eighty_columns() {
        let world = crate::world::loader::load_world(Path::new("data")).unwrap();
        let cfg = CreationConfig::load(Path::new("data/world/creation.json")).unwrap();
        let stats = StatsConfig::load(Path::new("data/world/stats.json")).unwrap();
        let reg = &world.object_registry;
        let mut d = at_profession("Ann");
        let mut screens = vec![d.screen(&cfg, &stats, reg)];
        for input in ["1", "suggested", "done"] {
            d.input(input, &cfg, &stats, reg);
            screens.push(d.screen(&cfg, &stats, reg));
        }
        assert_eq!(d.step, Step::Items);
        for input in ["1 5 7 9 17", "skip"] {
            d.input(input, &cfg, &stats, reg);
        }
        d.enable_ai_description();
        d.step = Step::Description;
        d.begin_description();
        let request = d.take_description_request().unwrap();
        screens.push(d.screen(&cfg, &stats, reg));
        d.description_reply(request, Err("Your description couldn't be written just now.".into()));
        screens.push(d.screen(&cfg, &stats, reg));
        d.begin_description();
        let next = d.take_description_request().unwrap();
        let long = "A tall, rangy figure with weathered skin and close-cropped grey hair. ".repeat(6);
        assert!(long.len() > 400);
        d.description_reply(next, Ok(long));
        screens.push(d.screen(&cfg, &stats, reg));
        d.step = Step::Confirm;
        screens.push(d.screen(&cfg, &stats, reg));
        for screen in screens {
            for line in crate::color::colorize(&screen, false).lines() {
                assert!(line.trim_end().chars().count() <= 80, "too wide: {line}");
            }
        }
    }

    #[test]
    fn locker_number_is_stable() {
        assert_eq!(locker_number("ann"), locker_number("ann"));
        assert_ne!(locker_number("ann"), locker_number("bo"));
        assert!(corporate_id("ann").starts_with("CL-"));
    }
}
