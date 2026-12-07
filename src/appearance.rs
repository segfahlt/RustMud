//! What a character looks like, chosen at creation on one sheet. It feeds
//! the AI-written description and gives the game the character's pronouns.

use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::color::escape_player_text;

pub const MIN_AGE: u8 = 18;
pub const MAX_AGE: u8 = 80;
pub const MAX_FEATURE: usize = 60;
/// Longest value typed for a descriptive line such as build or eyes.
pub const MAX_TRAIT: usize = 30;

pub const SEXES:       &[&str] = &["female", "male", "other"];
pub const HEIGHTS:     &[&str] = &["short", "below average", "average", "tall", "very tall"];
pub const BUILDS:      &[&str] = &["slight", "lean", "wiry", "athletic", "muscular", "average", "stocky", "broad", "heavy"];
pub const SKINS:       &[&str] = &["pale", "fair", "olive", "tan", "light brown", "brown", "dark brown", "black"];
pub const HAIR_COLORS: &[&str] = &["black", "dark brown", "brown", "auburn", "red", "blonde", "grey", "white"];
pub const HAIR_STYLES: &[&str] = &["cropped", "short", "shoulder-length", "long", "braided", "shaved", "bald"];
pub const EYES:        &[&str] = &["brown", "dark brown", "hazel", "green", "blue", "grey", "amber"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    pub sex:        String,
    pub age:        u8,
    pub height:     String,
    pub build:      String,
    pub skin:       String,
    pub hair_color: String,
    pub hair_style: String,
    pub eyes:       String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature:    Option<String>,
}

/// The lines of the sheet, in order; the number a player types is the index + 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field { Sex, Age, Height, Build, Skin, HairColor, HairStyle, Eyes, Feature }

pub const FIELDS: [Field; 9] = [
    Field::Sex, Field::Age, Field::Height, Field::Build, Field::Skin,
    Field::HairColor, Field::HairStyle, Field::Eyes, Field::Feature,
];

impl Field {
    fn label(self) -> &'static str {
        match self {
            Field::Sex       => "Sex",
            Field::Age       => "Age",
            Field::Height    => "Height",
            Field::Build     => "Build",
            Field::Skin      => "Skin",
            Field::HairColor => "Hair colour",
            Field::HairStyle => "Hair style",
            Field::Eyes      => "Eyes",
            Field::Feature   => "Feature",
        }
    }

    /// The fixed choices, or None for a field typed in (age, feature).
    pub fn options(self) -> Option<&'static [&'static str]> {
        match self {
            Field::Sex       => Some(SEXES),
            Field::Height    => Some(HEIGHTS),
            Field::Build     => Some(BUILDS),
            Field::Skin      => Some(SKINS),
            Field::HairColor => Some(HAIR_COLORS),
            Field::HairStyle => Some(HAIR_STYLES),
            Field::Eyes      => Some(EYES),
            Field::Age | Field::Feature => None,
        }
    }
}

pub fn pronouns(sex: &str) -> &'static str {
    match sex {
        "female" => "she/her",
        "male"   => "he/him",
        _        => "they/them",
    }
}

impl Appearance {
    pub fn random(rng: &mut impl Rng) -> Self {
        let pick = |rng: &mut _, list: &[&str]| list.choose(rng).copied().unwrap_or_default().to_string();
        Appearance {
            sex:        pick(rng, &SEXES[..2]),
            age:        rng.gen_range(22..=55),
            height:     pick(rng, HEIGHTS),
            build:      pick(rng, BUILDS),
            skin:       pick(rng, SKINS),
            hair_color: pick(rng, HAIR_COLORS),
            hair_style: pick(rng, HAIR_STYLES),
            eyes:       pick(rng, EYES),
            feature:    None,
        }
    }

    fn value(&self, field: Field) -> String {
        match field {
            Field::Sex       => format!("{:<14}({})", self.sex, pronouns(&self.sex)),
            Field::Age       => self.age.to_string(),
            Field::Height    => escape_player_text(&self.height),
            Field::Build     => escape_player_text(&self.build),
            Field::Skin      => escape_player_text(&self.skin),
            Field::HairColor => escape_player_text(&self.hair_color),
            Field::HairStyle => escape_player_text(&self.hair_style),
            Field::Eyes      => escape_player_text(&self.eyes),
            Field::Feature   => self.feature.as_deref().map_or("(none)".to_string(), escape_player_text),
        }
    }

    /// Sets a field from what the player typed: for sex a number or the start
    /// of a choice; for the descriptive lines a number or any short words; an
    /// age; or a feature ('none' clears it). Err is the reason.
    pub fn set(&mut self, field: Field, input: &str) -> Result<(), String> {
        let input: String = input.trim().chars().filter(|c| !c.is_control()).collect();
        match field {
            Field::Age => {
                let age = input.parse::<u8>().ok().filter(|a| (MIN_AGE..=MAX_AGE).contains(a))
                    .ok_or_else(|| format!("Type an age from {MIN_AGE} to {MAX_AGE}."))?;
                self.age = age;
            }
            Field::Feature => {
                if input.is_empty() {
                    return Err("Type a few words, or 'none'.".to_string());
                }
                if input.chars().count() > MAX_FEATURE {
                    return Err(format!("Keep it to {MAX_FEATURE} characters."));
                }
                self.feature = (!input.eq_ignore_ascii_case("none")).then_some(input);
            }
            Field::Sex => {
                let lower = input.to_lowercase();
                let found = lower.parse::<usize>().ok()
                    .filter(|n| (1..=SEXES.len()).contains(n))
                    .map(|n| SEXES[n - 1])
                    .or_else(|| SEXES.iter().find(|s| !lower.is_empty() && s.starts_with(&lower)).copied())
                    .ok_or_else(|| format!("'{}' isn't one of the choices for sex.", escape_player_text(&input)))?;
                self.sex = found.to_string();
            }
            _ => {
                // Only the description reads these, so any words will do; the
                // list is a set of suggestions and what random rolls draw from.
                let options = field.options().unwrap_or_default();
                let value = match input.parse::<usize>() {
                    Ok(n) if (1..=options.len()).contains(&n) => options[n - 1].to_string(),
                    Ok(_) => return Err(format!("Choose a number from 1 to {}, or type your own.", options.len())),
                    Err(_) if input.is_empty() => return Err("Type a choice or a few words of your own.".to_string()),
                    Err(_) if input.chars().count() > MAX_TRAIT =>
                        return Err(format!("Keep it to {MAX_TRAIT} characters.")),
                    Err(_) if input.contains(['{', '}', '<', '>']) =>
                        return Err("Use plain words, without brackets.".to_string()),
                    Err(_) => input.to_lowercase(),
                };
                match field {
                    Field::Sex       => self.sex = value,
                    Field::Height    => self.height = value,
                    Field::Build     => self.build = value,
                    Field::Skin      => self.skin = value,
                    Field::HairColor => self.hair_color = value,
                    Field::HairStyle => self.hair_style = value,
                    Field::Eyes      => self.eyes = value,
                    _                => {}
                }
            }
        }
        Ok(())
    }

    pub fn sheet(&self) -> String {
        let mut out = String::new();
        for (i, f) in FIELDS.iter().enumerate() {
            out.push_str(&format!("  {{Y}}{}.{{/}} {:<12} {{W}}{}{{/}}\n", i + 1, f.label(), self.value(*f)));
        }
        out
    }

    /// One field's choices, or what to type for it.
    pub fn field_prompt(field: Field) -> String {
        let mut out = format!("{{W}}{}{{/}}\n", field.label());
        match field.options() {
            Some(options) => {
                for (i, o) in options.iter().enumerate() {
                    let shown = if field == Field::Sex { format!("{o} ({})", pronouns(o)) } else { o.to_string() };
                    out.push_str(&format!("  {{Y}}{}.{{/}} {shown}\n", i + 1));
                }
                if field == Field::Sex {
                    out.push_str("Type a {G}number{/}, or {G}back{/} to leave it as it is: ");
                } else {
                    out.push_str(&format!("Type a {{G}}number{{/}}, your own words (up to {MAX_TRAIT} characters), \
                        or {{G}}back{{/}} to leave it as it is: "));
                }
            }
            None if field == Field::Age => out.push_str(&format!(
                "Type an age from {MIN_AGE} to {MAX_AGE}, or {{G}}back{{/}}: ")),
            None => out.push_str(&format!(
                "One thing others notice, such as 'scar across the chin' or 'missing two fingers', \
                 up to {MAX_FEATURE} characters.\nOr {{G}}none{{/}} for nothing, or {{G}}back{{/}}: ")),
        }
        out
    }

    /// The appearance as plain lines for an AI prompt.
    pub fn prompt_lines(&self) -> String {
        let hair = match self.hair_style.as_str() {
            "bald" | "shaved" => self.hair_style.clone(),
            style => format!("{}, {style}", self.hair_color),
        };
        let mut out = format!(
            "Sex: {} (pronouns {})\nAge: {}\nHeight: {}\nBuild: {}\nSkin: {}\nHair: {hair}\nEyes: {}\n",
            self.sex, pronouns(&self.sex), self.age, self.height, self.build, self.skin, self.eyes);
        if let Some(f) = &self.feature {
            out.push_str(&format!("Notable feature: {}\n", f.replace(['<', '>'], "")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn sample() -> Appearance {
        Appearance::random(&mut StdRng::seed_from_u64(1))
    }

    #[test]
    fn random_values_come_from_the_lists() {
        for seed in 0..50 {
            let a = Appearance::random(&mut StdRng::seed_from_u64(seed));
            assert!(SEXES.contains(&a.sex.as_str()) && BUILDS.contains(&a.build.as_str()));
            assert!((MIN_AGE..=MAX_AGE).contains(&a.age));
            assert!(a.feature.is_none());
        }
    }

    #[test]
    fn options_are_set_by_number_or_name() {
        let mut a = sample();
        a.set(Field::Sex, "3").unwrap();
        assert_eq!((a.sex.as_str(), pronouns(&a.sex)), ("other", "they/them"));
        a.set(Field::Sex, "fem").unwrap();
        assert_eq!(a.sex, "female");
        assert!(a.set(Field::Sex, "robot").unwrap_err().contains("isn't one of the choices for sex"));
        a.set(Field::Build, "5").unwrap();
        assert_eq!(a.build, "muscular");
        assert!(a.set(Field::Height, "9").unwrap_err().contains("from 1 to 5"));
    }

    #[test]
    fn descriptive_lines_take_any_short_words() {
        let mut a = sample();
        a.set(Field::Eyes, "One Blue, One Green").unwrap();
        assert_eq!(a.eyes, "one blue, one green");
        a.set(Field::Build, "built like a cargo loader").unwrap();
        assert_eq!(a.build, "built like a cargo loader");
        assert!(a.set(Field::Skin, &"x".repeat(MAX_TRAIT + 1)).is_err());
        assert!(a.set(Field::HairColor, "{R}red").is_err());
        assert!(a.set(Field::HairColor, "red</facts>").is_err());
        assert!(a.set(Field::HairColor, "  ").is_err());
    }

    #[test]
    fn age_and_feature_are_checked() {
        let mut a = sample();
        a.set(Field::Age, "34").unwrap();
        assert_eq!(a.age, 34);
        assert!(a.set(Field::Age, "17").is_err() && a.set(Field::Age, "old").is_err());
        a.set(Field::Feature, "scar across the chin").unwrap();
        assert_eq!(a.feature.as_deref(), Some("scar across the chin"));
        assert!(a.set(Field::Feature, &"x".repeat(MAX_FEATURE + 1)).is_err());
        a.set(Field::Feature, "NONE").unwrap();
        assert!(a.feature.is_none());
    }

    #[test]
    fn the_prompt_lines_name_pronouns_and_drop_colour_for_bald() {
        let mut a = sample();
        a.set(Field::Sex, "female").unwrap();
        a.set(Field::HairStyle, "bald").unwrap();
        let text = a.prompt_lines();
        assert!(text.contains("pronouns she/her") && text.contains("Hair: bald\n"), "{text}");
    }

    #[test]
    fn the_sheet_lists_every_field_numbered() {
        let sheet = sample().sheet();
        assert!(sheet.contains("1.") && sheet.contains("9.") && sheet.contains("(none)"));
    }
}
