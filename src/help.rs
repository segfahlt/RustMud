//! Help on things that are not commands (stats, vitals, the Eye's own
//! measures), from `data/world/help.json`. Numbers that live in other settings
//! are written as `{placeholders}` and filled in when shown, so the help
//! always agrees with the game.

use std::collections::HashSet;
use std::path::Path;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::commands::{help_text, registry};
use crate::game::GameState;
use crate::skills::SkillsConfig;
use crate::stats::{Ability, StatsConfig};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct HelpTopics {
    pub topics: Vec<HelpTopic>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct HelpTopic {
    pub name:     String,
    /// Other words that find the topic, such as "str" for Strength.
    #[serde(default)]
    pub keywords: Vec<String>,
    /// A stat's short name: the skills it governs are listed after the text.
    #[serde(default)]
    pub ability:  Option<String>,
    /// One paragraph per line; each is wrapped to fit 80 columns.
    pub text:     Vec<String>,
    #[serde(default)]
    pub see_also: Vec<String>,
}

const WIDTH: usize = 78;

impl HelpTopics {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Everything wrong with the topics: words that find two topics or hide a
    /// command's help, unknown stats, placeholders and cross-references.
    pub fn validate(&self, stats: &StatsConfig, skills: &SkillsConfig) -> Vec<String> {
        let mut errors = Vec::new();
        let exact_commands: HashSet<&str> = registry().all().iter()
            .flat_map(|d| std::iter::once(d.name).chain(d.aliases.iter().copied()))
            .collect();
        let mut seen = HashSet::new();
        for t in &self.topics {
            for word in t.words() {
                if !seen.insert(word.clone()) {
                    errors.push(format!("'{word}' finds more than one topic"));
                }
                if exact_commands.contains(word.as_str()) {
                    errors.push(format!("topic '{}': '{word}' finds a command, so its help would be hidden", t.name));
                }
            }
            if let Some(a) = &t.ability
                && Ability::parse(a).is_none()
            {
                errors.push(format!("topic '{}': unknown stat '{a}'", t.name));
            }
            for line in t.text.iter().map(|l| fill(l, stats, skills)) {
                if let Some(p) = unfilled(&line) {
                    errors.push(format!("topic '{}': unknown placeholder {{{p}}}", t.name));
                }
            }
        }
        for t in &self.topics {
            for other in &t.see_also {
                if self.find_exact(other).is_none() && registry().find(other).is_err() {
                    errors.push(format!("topic '{}': see also '{other}' is neither a topic nor a command", t.name));
                }
            }
        }
        errors
    }

    fn find_exact(&self, word: &str) -> Option<&HelpTopic> {
        let word = word.to_lowercase();
        self.topics.iter().find(|t| t.words().any(|w| w == word))
    }

    /// Topics whose name starts with `word`, for words that match no command.
    fn find_prefix(&self, word: &str) -> Vec<&HelpTopic> {
        let word = word.to_lowercase();
        if word.chars().count() < 2 {
            return vec![];
        }
        self.topics.iter().filter(|t| t.words().any(|w| w.starts_with(&word))).collect()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.topics.iter().map(|t| t.name.as_str())
    }
}

impl HelpTopic {
    fn words(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.name.to_lowercase()).chain(self.keywords.iter().map(|k| k.to_lowercase()))
    }

    fn render(&self, stats: &StatsConfig, skills: &SkillsConfig) -> String {
        let mut out = format!("{} [Topic]\n", self.name);
        for line in &self.text {
            out.push_str(&wrap(&fill(line, stats, skills), "  ", "  "));
        }
        if let Some(ability) = self.ability.as_deref().and_then(Ability::parse) {
            let mut governed: Vec<&str> = skills.skills.iter()
                .filter(|s| s.stats.contains(&ability))
                .map(|s| s.name.as_str())
                .collect();
            governed.sort_unstable();
            if !governed.is_empty() {
                let label = "{c}Skills:{/} ";
                out.push_str(&wrap(&format!("{label}{}.", governed.join(", ")), "  ", "          "));
            }
        }
        if !self.see_also.is_empty() {
            out.push_str(&format!("  {{c}}See also:{{/}} {}\n", self.see_also.join(", ")));
        }
        out
    }
}

/// `help`, `help <command>` or `help <topic>`. A topic's own name or keyword
/// comes first, then commands, then topics by the start of their name.
pub fn cmd_help(topic: Option<&str>, state: &GameState) -> String {
    let Some(word) = topic.map(str::trim).filter(|w| !w.is_empty()) else {
        return index(state);
    };
    let (stats, skills) = (&state.stats_cfg, &state.skills_cfg);
    if let Some(t) = state.help_topics.find_exact(word) {
        return t.render(stats, skills);
    }
    if registry().find(word).is_ok() {
        return help_text(Some(word));
    }
    if let Some(def) = find_skill_exact(word, skills) {
        return render_skill(def, state);
    }
    match state.help_topics.find_prefix(word).as_slice() {
        [t] => t.render(stats, skills),
        []  => match find_skill_prefix(word, skills).as_slice() {
            [def] => render_skill(def, state),
            []    => format!("No help available for '{}'.", crate::color::escape_player_text(word)),
            several => {
                let names: Vec<&str> = several.iter().map(|s| s.name.as_str()).collect();
                format!("Which: {}?", names.join(", "))
            }
        },
        several => {
            let names: Vec<&str> = several.iter().map(|t| t.name.as_str()).collect();
            format!("Which: {}?", names.join(", "))
        }
    }
}

fn find_skill_exact<'a>(word: &str, skills: &'a SkillsConfig) -> Option<&'a crate::skills::SkillDef> {
    let w = word.to_lowercase();
    let norm = w.replace(' ', "_");
    skills.skills.iter().find(|s| s.id == norm || s.id == w || s.name.to_lowercase() == w)
}

fn find_skill_prefix<'a>(word: &str, skills: &'a SkillsConfig) -> Vec<&'a crate::skills::SkillDef> {
    let w = word.to_lowercase();
    let norm = w.replace(' ', "_");
    skills.skills.iter()
        .filter(|s| s.id.starts_with(&norm) || s.name.to_lowercase().starts_with(&w))
        .collect()
}

fn skill_activities(id: &str) -> &'static str {
    match id {
        "melee"       => "Fighting in combat with a wielded melee weapon (knives, machetes, axes, spears).",
        "unarmed"     => "Fighting in combat with bare hands.",
        "firearms"    => "Fighting in combat with a wielded firearm (pistols, rifles).",
        "bows_thrown" => "Fighting in combat with a bow or thrown weapon.",
        "tactics"     => "Fighting in combat (each landed hit practises Tactics) and fleeing.",
        "butchery"    => "Harvesting meat, hides and parts from corpses with 'skin' / 'butcher'.",
        "conditioning"=> "Walking outdoors (harder on pristine/wild ground).",
        "navigation"  => "Walking outdoors, especially in wild or high-coherence zones.",
        "hauling"     => "Walking while carrying a heavy load (over half your carry limit).",
        "perception"  => "Using 'search' to look for hidden objects.",
        "medicine"    => "Treating injuries with medical items and injectors.",
        "xenobiology" => "Closely examining alien creatures with 'examine <creature>'.",
        "field_sense" => "Resisting coherence effects and sensing anomalies in the field.",
        _             => "No dedicated active trigger is wired yet; improve it via study or teaching.",
    }
}

fn render_skill(def: &crate::skills::SkillDef, state: &GameState) -> String {
    let skills = &state.skills_cfg;
    let gap = u32::from(skills.training.teaching.below_teacher);
    let ceiling = skills.training.study.ceiling;
    let mut out = format!(
        "{{W}}{}{{/}} {{K}}[Skill · {} · {}]{{/}}\n{{K}}{}{{/}}\n",
        def.name, def.group, def.era, "─".repeat(48)
    );
    out.push_str(&wrap(&def.description, "  ", "  "));
    let stat_names: Vec<&str> = def.stats.iter().map(|a| a.name()).collect();
    out.push_str(&format!("\n  {{c}}Stats:{{/}}      {}\n", stat_names.join(", ")));
    out.push_str(&format!("  {{c}}Untrained:{{/}}  {}\n", if def.untrained { "Yes" } else { "No (requires training)" }));
    if let Some(att) = &def.attunement {
        out.push_str(&format!("  {{c}}Attunement:{{/}} Requires {att}\n"));
    }
    if def.crafting {
        out.push_str("  {c}Type:{/}       Crafting skill\n");
    }
    if !def.related.is_empty() {
        let rel: Vec<String> = def.related.iter()
            .map(|id| skills.skill(id).map_or_else(|| id.clone(), |d| d.name.clone()))
            .collect();
        out.push_str(&format!("  {{c}}Related:{{/}}    {}\n", rel.join(", ")));
    }

    out.push_str("\n  {c}Trains from:{/}\n");
    out.push_str(&wrap(skill_activities(&def.id), "    ", "    "));
    out.push_str(&wrap(
        &format!("Also via {{y}}study{{/}} (up to {ceiling}) or {{y}}teach{{/}}/{{y}}learn{{/}} (up to {gap} below teacher)."),
        "    ", "    ",
    ));

    let mut trainers: Vec<(String, u32, u32)> = state.world.npc_templates.values()
        .filter_map(|npc| {
            let val = npc.teaches.as_ref()?.skills.get(&def.id).copied()?;
            Some((npc.short.clone(), val, val.saturating_sub(gap)))
        })
        .collect();
    trainers.sort_by(|a, b| a.0.cmp(&b.0));
    out.push_str("\n  {c}NPC trainers:{/}\n");
    if trainers.is_empty() {
        out.push_str("    None currently.\n");
    } else {
        for (name, val, cap) in trainers {
            out.push_str(&format!("    {{y}}{name}{{/}} — skill {val} (teaches up to {cap}; {{c}}ask <npc> teach{{/}})\n"));
        }
    }
    out.push_str("\n  {c}See also:{/} {y}skills{/}, {y}learn{/}, {y}study{/}, {y}teach{/}, {y}help training{/}");
    out
}

fn index(state: &GameState) -> String {
    let mut out = help_text(None);
    let mut names: Vec<&str> = state.help_topics.names().collect();
    names.sort_unstable();
    if !names.is_empty() {
        out.push_str("\nTopics (help <topic>)\n");
        out.push_str(&wrap(&names.join(", "), "  ", "  "));
    }
    out
}

fn fill(line: &str, stats: &StatsConfig, skills: &SkillsConfig) -> String {
    // Thresholds, not ranges: Attunement is fractional, so 9.6 is still the first stage.
    let stages: Vec<String> = stats.attunement_stages.iter().enumerate().map(|(i, s)| match i {
        0 => format!("{} to begin with", s.name),
        _ => format!("{} from {}", s.name, s.min),
    }).collect();
    [
        ("stat_max", stats.stat_max.to_string()),
        ("total_max", stats.total_max.to_string()),
        ("buy_budget", stats.point_buy.budget.to_string()),
        ("buy_base", stats.point_buy.base.to_string()),
        ("buy_max", stats.point_buy.max.to_string()),
        ("hp_base", stats.vitals.hp_base.to_string()),
        ("hp_per_con", stats.vitals.hp_per_con.to_string()),
        ("stamina_base", stats.vitals.stamina_base.to_string()),
        ("stamina_per_con", stats.vitals.stamina_per_con.to_string()),
        ("hp_per_conditioning", stats.vitals.hp_per_conditioning.to_string()),
        ("stamina_per_conditioning", stats.vitals.stamina_per_conditioning.to_string()),
        ("check_per_mod", skills.training.check.per_modifier.to_string()),
        ("gain_chance", format!("{:.0}", skills.training.gain.chance * 100.0)),
        ("challenge_margin", skills.training.gain.challenge_margin.to_string()),
        ("gain_cooldown", skills.training.gain.cooldown_secs.to_string()),
        ("study_ceiling", skills.training.study.ceiling.to_string()),
        ("teach_gap", skills.training.teaching.below_teacher.to_string()),
        ("teach_multiplier", format!("{}", skills.training.teaching.multiplier)),
        ("teach_daily", format!("{:.1}", skills.training.teaching.daily_points)),
        ("insight_minutes", skills.training.study.minutes_per_insight.to_string()),
        ("insight_cap", skills.training.study.insight_cap.to_string()),
        ("general_cost", skills.training.study.general_cost.to_string()),
        ("specialist_cost", skills.training.study.specialist_cost.to_string()),
        ("start_friction", stats.start.friction.to_string()),
        ("start_composure", stats.start.composure.to_string()),
        ("stages", stages.join(", ")),
        ("skill_cap", skills.cap.to_string()),
        ("carry_base", crate::carrying::kg(stats.carrying.base)),
        ("carry_per_str", crate::carrying::kg(stats.carrying.per_str)),
        ("carry_per_hauling", crate::carrying::kg(stats.carrying.per_hauling)),
        ("carry_at_ten", crate::carrying::kg(stats.carrying.base + 10 * stats.carrying.per_str)),
        ("hauling_from", format!("{:.0}", stats.carrying.hauling_from * 100.0)),
    ].iter().fold(line.to_string(), |text, (key, value)| text.replace(&format!("{{{key}}}"), value))
}

/// A `{placeholder}` left in the text: lower-case words of two letters or
/// more, which colour codes such as `{c}` and `{/}` never are.
fn unfilled(line: &str) -> Option<&str> {
    line.split('{').skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(inside, _)| inside))
        .find(|inside| inside.len() >= 2 && inside.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
}

/// Word-wraps one paragraph to `WIDTH` visible columns, colour codes not counted.
pub fn wrap(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    let mut line = first.to_string();
    let mut width = first.chars().count();
    let mut empty = true;
    for word in text.split_whitespace() {
        let seen = crate::color::colorize(word, false).chars().count();
        if !empty && width + 1 + seen > WIDTH {
            out.push_str(&line);
            out.push('\n');
            line = rest.to_string();
            width = rest.chars().count();
            empty = true;
        }
        if !empty {
            line.push(' ');
            width += 1;
        }
        line.push_str(word);
        width += seen;
        empty = false;
    }
    out.push_str(&line);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> (HelpTopics, StatsConfig, SkillsConfig) {
        (HelpTopics::load(Path::new("data/world/help.json")).unwrap(),
         StatsConfig::load(Path::new("data/world/stats.json")).unwrap(),
         SkillsConfig::load(Path::new("data/world/skills.json")).unwrap())
    }

    fn state() -> GameState {
        let mut s = GameState::new(crate::world::World::new());
        (s.help_topics, s.stats_cfg, s.skills_cfg) = shipped();
        s
    }

    fn shown(text: &str) -> String {
        crate::color::colorize(text, false)
    }

    #[test]
    fn the_shipped_topics_are_valid_and_fit_eighty_columns() {
        let (topics, stats, skills) = shipped();
        assert_eq!(topics.validate(&stats, &skills), Vec::<String>::new());
        for t in &topics.topics {
            let text = shown(&t.render(&stats, &skills));
            assert!(text.lines().all(|l| l.chars().count() <= 80), "{text}");
        }
        assert!(shown(&index(&state())).lines().all(|l| l.chars().count() <= 80));
    }

    #[test]
    fn everything_on_the_score_screen_has_a_topic() {
        let s = state();
        for word in ["str", "dex", "con", "int", "wis", "cha", "strength", "stat total", "hit points", "hp",
                     "stamina", "attunement", "exposure", "friction", "composure", "modifier"] {
            assert!(s.help_topics.find_exact(word).is_some(), "no topic for '{word}'");
        }
    }

    #[test]
    fn a_stat_topic_lists_its_skills_and_fills_in_the_numbers() {
        let s = state();
        let text = shown(&cmd_help(Some("str"), &s));
        assert!(text.starts_with("Strength [Topic]\n"), "{text}");
        assert!(text.contains("Athletics") && text.contains("Skills:"), "{text}");
        let text = shown(&cmd_help(Some("hit points"), &s));
        let v = &s.stats_cfg.vitals;
        assert!(text.contains(&format!("{} + {} × CON", v.hp_base, v.hp_per_con)), "{text}");
        assert!(shown(&cmd_help(Some("attunement"), &s)).contains("unattuned to begin with, early from 10,"));
        assert!(!text.contains("{hp_base}"));
    }

    #[test]
    fn topics_come_before_commands_and_commands_before_topic_prefixes() {
        let s = state();
        assert!(shown(&cmd_help(Some("score"), &s)).starts_with("score [Info]"), "a command keeps its help");
        assert!(cmd_help(Some("Composure"), &s).starts_with("Composure [Topic]"), "any case");
        assert!(cmd_help(Some("expo"), &s).starts_with("Exposure [Topic]"), "by the start of the name");
        assert_eq!(cmd_help(Some("x{r}yz"), &s), "No help available for 'x{{r}yz'.");
        assert!(shown(&cmd_help(None, &s)).contains("Topics (help <topic>)\n  Attunement"));
    }

    #[test]
    fn validation_catches_clashes_unknown_stats_and_placeholders() {
        let (mut topics, stats, skills) = shipped();
        topics.topics[0].keywords.push("look".into());
        let first = topics.topics[0].name.clone();
        topics.topics[1].keywords.push(first);
        topics.topics[2].ability = Some("luck".into());
        topics.topics[3].text.push("Up to {nonsense}.".into());
        topics.topics[4].see_also.push("juggling".into());
        let errors = topics.validate(&stats, &skills).join("\n");
        for want in ["'look' finds a command", "finds more than one topic", "unknown stat 'luck'",
                     "unknown placeholder {nonsense}", "see also 'juggling'"] {
            assert!(errors.contains(want), "missing {want}: {errors}");
        }
    }

    #[test]
    fn wrap_breaks_at_the_width_ignoring_colour_codes() {
        let text = wrap(&format!("{{c}}Label:{{/}} {}", "word ".repeat(30)), "  ", "    ");
        assert!(text.lines().all(|l| shown(l).chars().count() <= WIDTH), "{text}");
        assert!(text.lines().nth(1).unwrap().starts_with("    word"));
    }

    #[test]
    fn every_skill_has_dynamic_help_within_eighty_columns() {
        let (topics, stats, skills) = shipped();
        let mut s = GameState::new(crate::world::World::new());
        s.help_topics = topics;
        s.stats_cfg = stats;
        s.skills_cfg = skills.clone();
        for def in &skills.skills {
            let out = cmd_help(Some(&def.id), &s);
            let plain = shown(&out);
            assert!(plain.contains(&def.name), "missing name for {}: {plain}", def.id);
            assert!(plain.contains("Trains from:"), "missing trains for {}: {plain}", def.id);
            assert!(plain.contains("NPC trainers:"), "missing trainers for {}: {plain}", def.id);
            for line in plain.lines() {
                assert!(line.chars().count() <= WIDTH, "skill {} too wide: '{line}'", def.id);
            }
        }
    }
}
