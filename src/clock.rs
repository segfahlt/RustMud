//! Game time. One game day lasts `real_minutes_per_game_day` real minutes.
//! Game time follows the wall clock, so the world keeps ageing while the
//! server is down and time-based jobs catch up on the next tick.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::world::evolution::EvolutionConfig;

pub const GAME_SECS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeConfig {
    pub real_minutes_per_game_day: u32,
    pub tick_seconds:              u64,
    pub evolution:                 EvolutionConfig,
    /// Game days before an item a player dropped decays away.
    pub dropped_item_game_days:    u32,
}

impl Default for TimeConfig {
    fn default() -> Self {
        TimeConfig { real_minutes_per_game_day: 120, tick_seconds: 10, evolution: EvolutionConfig::default(),
                     dropped_item_game_days: 2 }
    }
}

impl TimeConfig {
    /// A missing file means the defaults; an unreadable or invalid one is an error.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t)                                                   => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound      => return Ok(Self::default()),
            Err(e)                                                  => return Err(format!("{}: {e}", path.display())),
        };
        let cfg: TimeConfig = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if cfg.real_minutes_per_game_day == 0 || cfg.tick_seconds == 0 || cfg.dropped_item_game_days == 0 {
            return Err(format!("{}: real_minutes_per_game_day, tick_seconds and dropped_item_game_days must be above 0",
                               path.display()));
        }
        Ok(cfg)
    }
}

/// The clock is stored as an anchor: game time `game_secs` at real time `unix_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameClock {
    pub unix_ms:                   u64,
    pub game_secs:                 u64,
    pub real_minutes_per_game_day: u32,
    /// Latest wall-clock time seen. Game time never runs backwards when the host
    /// clock is stepped back (NTP, WSL resume): it pauses until `observe` re-anchors.
    #[serde(default)]
    pub seen_ms:                   u64,
}

impl GameClock {
    /// A new world starts at dawn of day 1.
    pub fn start(unix_ms: u64, real_minutes_per_game_day: u32) -> Self {
        GameClock { unix_ms, game_secs: 6 * 3600, real_minutes_per_game_day, seen_ms: unix_ms }
    }

    /// Records the wall clock. After a backward step, game time carries on from
    /// where it was instead of repeating.
    pub fn observe(&mut self, unix_ms: u64) {
        if unix_ms < self.seen_ms {
            self.game_secs = self.game_secs_at(self.seen_ms);
            self.unix_ms = unix_ms;
        }
        self.seen_ms = unix_ms;
    }

    /// Keeps the saved game time and switches to a new day length from `unix_ms` on,
    /// so changing the setting does not make the date jump.
    pub fn with_day_length(self, real_minutes_per_game_day: u32, unix_ms: u64) -> Self {
        if real_minutes_per_game_day == self.real_minutes_per_game_day {
            return self;
        }
        GameClock { unix_ms, game_secs: self.game_secs_at(unix_ms), real_minutes_per_game_day, seen_ms: unix_ms }
    }

    pub fn game_secs_at(&self, unix_ms: u64) -> u64 {
        let real_ms = unix_ms.max(self.seen_ms).saturating_sub(self.unix_ms) as u128;
        let per_day_ms = self.real_minutes_per_game_day as u128 * 60_000;
        self.game_secs + (real_ms * GAME_SECS_PER_DAY as u128 / per_day_ms) as u64
    }

    pub fn now(&self) -> u64 {
        self.game_secs_at(unix_ms_now())
    }
}

pub fn unix_ms_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn game_days(days: u32) -> u64 {
    days as u64 * GAME_SECS_PER_DAY
}

pub fn format_game_time(game_secs: u64) -> String {
    let secs = game_secs % GAME_SECS_PER_DAY;
    format!("day {}, {:02}:{:02}", game_secs / GAME_SECS_PER_DAY + 1, secs / 3600, secs % 3600 / 60)
}

pub fn describe_time(game_secs: u64) -> String {
    let day = game_secs / GAME_SECS_PER_DAY + 1;
    let secs = game_secs % GAME_SECS_PER_DAY;
    let (hour, minute) = (secs / 3600, secs % 3600 / 60);
    let part = match hour {
        0..=4   => "deep in the night",
        5..=6   => "dawn",
        7..=11  => "morning",
        12..=13 => "midday",
        14..=16 => "mid-afternoon",
        17..=19 => "evening",
        _       => "night",
    };
    format!("It is {part} on day {day} ({hour:02}:{minute:02}).\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: u64 = 3_600_000;

    #[test]
    fn two_real_hours_make_one_game_day() {
        let c = GameClock { unix_ms: 1_000, game_secs: 0, real_minutes_per_game_day: 120, seen_ms: 0 };
        assert_eq!(c.game_secs_at(1_000 + 2 * HOUR_MS), GAME_SECS_PER_DAY);
        assert_eq!(c.game_secs_at(1_000 + 5 * 60_000), 3600, "5 real minutes = 1 game hour");
    }

    #[test]
    fn clock_does_not_run_backwards() {
        let c = GameClock { unix_ms: 10 * HOUR_MS, game_secs: 500, real_minutes_per_game_day: 120, seen_ms: 0 };
        assert_eq!(c.game_secs_at(HOUR_MS), 500);
    }

    #[test]
    fn changing_day_length_keeps_the_date() {
        let c = GameClock { unix_ms: 0, game_secs: 0, real_minutes_per_game_day: 120, seen_ms: 0 };
        let now = 4 * HOUR_MS;
        let c3 = c.with_day_length(180, now);
        assert_eq!(c3.game_secs_at(now), c.game_secs_at(now));
        assert_eq!(c3.game_secs_at(now + 3 * HOUR_MS), c.game_secs_at(now) + GAME_SECS_PER_DAY);
    }

    #[test]
    fn same_day_length_keeps_the_anchor() {
        let c = GameClock { unix_ms: 7, game_secs: 9, real_minutes_per_game_day: 120, seen_ms: 0 };
        assert_eq!(c.with_day_length(120, 99_999), c);
    }

    #[test]
    fn host_clock_stepping_back_does_not_rewind_game_time() {
        let mut c = GameClock::start(0, 120);
        c.observe(HOUR_MS);
        let before = c.game_secs_at(HOUR_MS);
        assert_eq!(c.game_secs_at(HOUR_MS - 600_000), before, "paused until re-anchored");
        c.observe(HOUR_MS - 600_000);
        assert_eq!(c.game_secs_at(HOUR_MS - 600_000), before);
        assert_eq!(c.game_secs_at(HOUR_MS - 300_000), before + 3600, "then runs on from there");
    }

    #[test]
    fn old_saves_without_seen_time_still_load() {
        let c: GameClock = serde_json::from_str(r#"{"unix_ms":5,"game_secs":9,"real_minutes_per_game_day":120}"#).unwrap();
        assert_eq!(c.seen_ms, 0);
    }

    #[test]
    fn new_world_starts_at_dawn_of_day_one() {
        assert_eq!(describe_time(GameClock::start(0, 120).game_secs_at(0)), "It is dawn on day 1 (06:00).\n");
    }

    #[test]
    fn describes_time_of_day() {
        assert_eq!(describe_time(13 * GAME_SECS_PER_DAY + 14 * 3600 + 20 * 60), "It is mid-afternoon on day 14 (14:20).\n");
        assert_eq!(describe_time(23 * 3600 + 59 * 60), "It is night on day 1 (23:59).\n");
    }

    #[test]
    fn formats_game_time() {
        assert_eq!(format_game_time(GAME_SECS_PER_DAY + 9 * 3600 + 5 * 60), "day 2, 09:05");
    }

    #[test]
    fn missing_config_file_means_defaults() {
        assert_eq!(TimeConfig::load(Path::new("/nonexistent/clock.json")).unwrap(), TimeConfig::default());
    }

    #[test]
    fn config_is_validated_and_partial_keys_default() {
        let dir = std::env::temp_dir().join(format!("rustmud_clock_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clock.json");
        std::fs::write(&path, r#"{ "real_minutes_per_game_day": 0 }"#).unwrap();
        assert!(TimeConfig::load(&path).is_err());
        std::fs::write(&path, r#"{ "real_minutes_per_game_day": 180,
            "evolution": { "thresholds": { "marked": 8 }, "hold_game_days": { "road": 200 } } }"#).unwrap();
        let cfg = TimeConfig::load(&path).unwrap();
        assert_eq!((cfg.real_minutes_per_game_day, cfg.tick_seconds), (180, 10));
        assert_eq!((cfg.evolution.thresholds.marked, cfg.evolution.thresholds.trail), (8, 150), "unset keys keep defaults");
        assert_eq!((cfg.evolution.hold_game_days.road, cfg.evolution.hold_game_days.path), (200, 5));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
