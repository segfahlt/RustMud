//! Area evolution from human traffic (design/game-clock.md). All times are game seconds.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use super::hex::EvolutionStage;
use crate::clock::game_days;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EvolutionConfig {
    pub window_game_days: u32,
    /// Recent visits needed to reach each stage. Road is reached by construction only.
    pub thresholds:       Thresholds,
    /// Game days of low traffic before an Area slides back from each stage.
    pub hold_game_days:   Holds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    pub marked:   u32,
    pub path:     u32,
    pub footpath: u32,
    pub trail:    u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holds {
    pub marked:   u32,
    pub path:     u32,
    pub footpath: u32,
    pub trail:    u32,
    pub road:     u32,
}

impl Default for EvolutionConfig {
    fn default() -> Self {
        EvolutionConfig { window_game_days: 7, thresholds: Thresholds::default(), hold_game_days: Holds::default() }
    }
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds { marked: 5, path: 20, footpath: 60, trail: 150 }
    }
}

impl Default for Holds {
    fn default() -> Self {
        Holds { marked: 2, path: 5, footpath: 10, trail: 20, road: 120 }
    }
}

impl EvolutionConfig {
    /// Road has no traffic threshold of its own; it is judged against Trail's.
    fn threshold(&self, stage: EvolutionStage) -> u32 {
        use EvolutionStage::*;
        match stage {
            Pristine           => 0,
            Marked             => self.thresholds.marked,
            Path               => self.thresholds.path,
            Footpath           => self.thresholds.footpath,
            Trail | Road       => self.thresholds.trail,
        }
    }

    fn hold(&self, stage: EvolutionStage, coherence: u8) -> u64 {
        use EvolutionStage::*;
        let days = match stage {
            Pristine => 0,
            Marked   => self.hold_game_days.marked,
            Path     => self.hold_game_days.path,
            Footpath => self.hold_game_days.footpath,
            Trail    => self.hold_game_days.trail,
            Road     => self.hold_game_days.road,
        };
        game_days(days) * 100 / (100 + coherence.min(100) as u64)
    }

    fn window_secs(&self) -> u64 {
        game_days(self.window_game_days)
    }
}

/// Stages reachable by walking alone.
fn next_by_traffic(stage: EvolutionStage) -> Option<EvolutionStage> {
    use EvolutionStage::*;
    match stage {
        Pristine => Some(Marked),
        Marked   => Some(Path),
        Path     => Some(Footpath),
        Footpath => Some(Trail),
        Trail | Road => None,
    }
}

fn previous(stage: EvolutionStage) -> Option<EvolutionStage> {
    use EvolutionStage::*;
    match stage {
        Pristine => None,
        Marked   => Some(Pristine),
        Path     => Some(Marked),
        Footpath => Some(Path),
        Trail    => Some(Footpath),
        Road     => Some(Trail),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Evolution {
    pub stage:        EvolutionStage,
    pub visit_count:  u32,
    /// Arrivals per game hour, oldest first: (game hour, count).
    pub traffic:      VecDeque<(u64, u32)>,
    pub last_visited: Option<u64>,
    pub stage_since:  u64,
    /// When traffic fell below half the current stage's threshold; None while it is not.
    pub low_since:    Option<u64>,
}

impl Evolution {
    pub fn record_arrival(&mut self, now: u64) {
        self.visit_count = self.visit_count.saturating_add(1);
        self.last_visited = Some(now);
        let hour = now / 3600;
        match self.traffic.back_mut() {
            Some((h, n)) if *h == hour => *n = n.saturating_add(1),
            _                          => self.traffic.push_back((hour, 1)),
        }
    }

    fn expires_at(hour: u64, cfg: &EvolutionConfig) -> u64 {
        hour * 3600 + cfg.window_secs()
    }

    pub fn recent_visits(&self, now: u64, cfg: &EvolutionConfig) -> u32 {
        self.traffic.iter()
            .filter(|&&(h, _)| Self::expires_at(h, cfg) > now)
            .map(|&(_, n)| n)
            .sum()
    }

    /// When the visits still in the window last dropped below `threshold / 2`.
    /// Uses buckets not yet pruned, so after downtime the answer is exact.
    fn dropped_below_half_at(&self, threshold: u32, cfg: &EvolutionConfig) -> u64 {
        let mut total: u32 = self.traffic.iter().map(|&(_, n)| n).sum();
        let mut at = 0;
        for &(h, n) in &self.traffic {
            if total * 2 < threshold {
                break;
            }
            total -= n;
            at = Self::expires_at(h, cfg);
        }
        at
    }

    pub fn next_threshold(&self, cfg: &EvolutionConfig) -> Option<(EvolutionStage, u32)> {
        next_by_traffic(self.stage).map(|s| (s, cfg.threshold(s)))
    }

    /// Traffic below this count starts the slide-back hold; None at Pristine.
    pub fn low_traffic_below(&self, cfg: &EvolutionConfig) -> Option<u32> {
        previous(self.stage).map(|_| cfg.threshold(self.stage).div_ceil(2))
    }

    pub fn slides_back_at(&self, coherence: u8, cfg: &EvolutionConfig) -> Option<u64> {
        self.low_since.map(|since| since + cfg.hold(self.stage, coherence))
    }

    /// Advances at most one stage per call, so busy Areas grow a stage per tick;
    /// slides back as many stages as are overdue, so downtime is caught up.
    /// The Area never slides below `floor`.
    pub fn update(&mut self, now: u64, coherence: u8, floor: EvolutionStage, cfg: &EvolutionConfig)
        -> Option<EvolutionStage>
    {
        let start = self.stage;
        let recent = self.recent_visits(now, cfg);
        loop {
            if let Some(next) = next_by_traffic(self.stage).filter(|&n| recent >= cfg.threshold(n)) {
                self.stage = next;
                self.stage_since = now;
                self.low_since = None;
                break;
            }
            let Some(lower) = previous(self.stage) else {
                self.low_since = None;
                break;
            };
            let threshold = cfg.threshold(self.stage);
            if recent * 2 >= threshold {
                self.low_since = None;
                break;
            }
            let since = match self.low_since {
                Some(t) => t,
                None    => self.dropped_below_half_at(threshold, cfg).max(self.stage_since),
            };
            self.low_since = Some(since);
            let due = since + cfg.hold(self.stage, coherence);
            if lower < floor || now < due {
                break;
            }
            self.stage = lower;
            self.stage_since = due;
            self.low_since = None;
        }
        self.traffic.retain(|&(h, _)| Self::expires_at(h, cfg) > now);
        (self.stage != start).then_some(self.stage)
    }
}

/// The line an Area shows for its stage until AI re-description exists.
pub fn stage_line(stage: EvolutionStage) -> Option<&'static str> {
    use EvolutionStage::*;
    match stage {
        Pristine => None,
        Marked   => Some("Footprints and broken stems show that someone has passed this way."),
        Path     => Some("A faint path threads through the growth here."),
        Footpath => Some("A footpath of beaten earth runs through here."),
        Trail    => Some("A well-worn trail, wide enough for two abreast, runs through here."),
        Road     => Some("A built road runs through here."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EvolutionStage::*;

    const DAY: u64 = 86_400;

    fn cfg() -> EvolutionConfig { EvolutionConfig::default() }

    fn walk(e: &mut Evolution, n: u32, now: u64) {
        for _ in 0..n {
            e.record_arrival(now);
        }
    }

    fn at(stage: EvolutionStage, since: u64) -> Evolution {
        Evolution { stage, stage_since: since, ..Evolution::default() }
    }

    #[test]
    fn arrivals_are_counted_per_game_hour() {
        let mut e = Evolution::default();
        walk(&mut e, 3, 100);
        walk(&mut e, 2, 3700);
        assert_eq!(e.traffic, VecDeque::from([(0, 3), (1, 2)]));
        assert_eq!((e.visit_count, e.last_visited), (5, Some(3700)));
    }

    #[test]
    fn visits_leave_the_window_after_seven_game_days() {
        let mut e = Evolution::default();
        walk(&mut e, 4, 0);
        assert_eq!(e.recent_visits(7 * DAY - 1, &cfg()), 4);
        assert_eq!(e.recent_visits(7 * DAY, &cfg()), 0);
    }

    #[test]
    fn pacing_one_player_counts_every_arrival() {
        let mut e = Evolution::default();
        walk(&mut e, 5, 10);
        assert_eq!(e.update(10, 0, Pristine, &cfg()), Some(Marked));
    }

    #[test]
    fn heavy_traffic_advances_one_stage_per_tick_up_to_trail() {
        let mut e = Evolution::default();
        walk(&mut e, 10_000, 10);
        for (t, stage) in [(10, Marked), (20, Path), (30, Footpath), (40, Trail)] {
            assert_eq!(e.update(t, 0, Pristine, &cfg()), Some(stage));
        }
        assert_eq!(e.update(50, 0, Pristine, &cfg()), None, "never Road");
    }

    #[test]
    fn traffic_between_half_and_threshold_holds_the_stage() {
        let mut e = at(Path, 0);
        walk(&mut e, 10, 0);
        assert_eq!(e.update(6 * DAY, 0, Pristine, &cfg()), None);
        assert_eq!(e.low_since, None);
    }

    #[test]
    fn neglected_area_slides_back_one_stage_after_its_hold() {
        let mut e = at(Path, 0);
        assert_eq!(e.update(5 * DAY - 1, 0, Pristine, &cfg()), None);
        assert_eq!(e.update(5 * DAY, 0, Pristine, &cfg()), Some(Marked));
        assert_eq!(e.update(5 * DAY + 1, 0, Pristine, &cfg()), None, "Marked's own hold starts fresh");
        assert_eq!(e.update(7 * DAY, 0, Pristine, &cfg()), Some(Pristine));
    }

    #[test]
    fn long_downtime_catches_up_stage_by_stage() {
        let mut e = at(Road, 0);
        let all = (120 + 20 + 10 + 5 + 2) * DAY;
        assert_eq!(e.update(all - 1, 0, Pristine, &cfg()), Some(Marked));
        assert_eq!(e.update(all, 0, Pristine, &cfg()), Some(Pristine));
    }

    #[test]
    fn road_slides_back_much_more_slowly_than_trail() {
        let mut road = at(Road, 0);
        let mut trail = at(Trail, 0);
        assert_eq!(trail.update(20 * DAY, 0, Pristine, &cfg()), Some(Footpath));
        assert_eq!(road.update(20 * DAY, 0, Pristine, &cfg()), None);
        assert_eq!(road.update(120 * DAY, 0, Pristine, &cfg()), Some(Trail));
    }

    #[test]
    fn coherence_speeds_reclaiming_up_to_double() {
        let mut e = at(Path, 0);
        assert_eq!(e.update(5 * DAY / 2, 100, Pristine, &cfg()), Some(Marked));
        let mut e = at(Path, 0);
        assert_eq!(e.update(5 * DAY * 100 / 150 - 1, 50, Pristine, &cfg()), None);
        assert_eq!(e.update(5 * DAY * 100 / 150, 50, Pristine, &cfg()), Some(Marked));
    }

    #[test]
    fn permanent_fixture_floor_stops_the_slide() {
        let mut e = at(Trail, 0);
        assert_eq!(e.update(1000 * DAY, 0, Footpath, &cfg()), Some(Footpath));
        assert_eq!(e.stage, Footpath);
    }

    #[test]
    fn low_traffic_clock_starts_when_visits_leave_the_window() {
        let mut e = at(Path, 0);
        walk(&mut e, 20, 0);
        assert_eq!(e.update(1, 0, Pristine, &cfg()), None);
        // The visits leave the window at day 7; Path's 5-day hold ends at day 12.
        assert_eq!(e.update(12 * DAY - 1, 0, Pristine, &cfg()), None);
        assert_eq!(e.low_since, Some(7 * DAY));
        assert_eq!(e.update(12 * DAY, 0, Pristine, &cfg()), Some(Marked));
    }

    #[test]
    fn downtime_uses_the_moment_traffic_actually_fell() {
        let mut e = at(Path, 0);
        walk(&mut e, 20, 0);
        assert_eq!(e.update(30 * DAY, 0, Pristine, &cfg()), Some(Pristine),
            "low from day 7: Path→Marked at 12, Marked→Pristine at 14");
        assert_eq!(e.stage_since, 14 * DAY);
    }

    #[test]
    fn renewed_traffic_cancels_a_pending_slide() {
        let mut e = at(Path, 0);
        e.update(4 * DAY, 0, Pristine, &cfg());
        assert!(e.low_since.is_some());
        walk(&mut e, 10, 4 * DAY);
        assert_eq!(e.update(4 * DAY + 1, 0, Pristine, &cfg()), None);
        assert_eq!(e.low_since, None);
        assert_eq!(e.update(9 * DAY, 0, Pristine, &cfg()), None);
    }

    #[test]
    fn expired_traffic_is_pruned() {
        let mut e = Evolution::default();
        walk(&mut e, 3, 0);
        walk(&mut e, 1, 6 * DAY);
        e.update(7 * DAY, 0, Pristine, &cfg());
        assert_eq!(e.traffic.len(), 1);
    }

    #[test]
    fn slide_back_time_is_reported() {
        let mut e = at(Footpath, 0);
        e.update(DAY, 0, Pristine, &cfg());
        assert_eq!(e.slides_back_at(0, &cfg()), Some(10 * DAY));
        assert_eq!(e.next_threshold(&cfg()), Some((Trail, 150)));
    }

    #[test]
    fn low_traffic_limit_matches_the_slide_rule() {
        let mut e = at(Marked, 0);
        assert_eq!(e.low_traffic_below(&cfg()), Some(3));
        walk(&mut e, 3, 0);
        e.update(1, 0, Pristine, &cfg());
        assert_eq!(e.low_since, None, "3 visits is not below the limit");
        assert_eq!(at(Road, 0).low_traffic_below(&cfg()), Some(75));
        assert_eq!(at(Pristine, 0).low_traffic_below(&cfg()), None);
    }

    #[test]
    fn every_stage_above_pristine_has_a_line() {
        assert!(stage_line(Pristine).is_none());
        for s in [Marked, Path, Footpath, Trail, Road] {
            assert!(stage_line(s).is_some());
        }
    }
}
