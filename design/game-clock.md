# Game Clock and Area Evolution

Status: **Implemented** (`src/clock.rs`, `src/world/evolution.rs`, `data/world/clock.json`, `time` & `areainfo` commands; decisions taken 2026-12-06). Numbers marked *tunable* are starting values,
all read from configuration; expect to adjust them after play.

Related: `design/world-structure.md` (Area Evolution — the model this doc puts numbers on), `design/fixtures.md`
(permanence and `minimum_stage`).

---

## Game Clock

The world runs on its own calendar.

| | Value |
|---|---|
| One game day | **2 real hours** (configurable) |
| One game hour | 5 real minutes |
| Clock tick | every 10 real seconds (2 game minutes) |

MUD sessions typically last several hours, so a regular player sees the full day cycle within a session.

**Source of time.** Game time is derived from real wall-clock time and a fixed epoch stored in the world save:
`game_time = (now - epoch) × (24 h / day_length)`. The clock therefore keeps running while the server is down; jobs
that depend on elapsed time (decay) catch up on the first tick after a restart. Changing the day length re-anchors
the epoch so the current game date does not jump.

A new world starts at 06:00 on day 1.

**Configuration.** `data/world/clock.json` holds the clock and every evolution number in this doc:

```json
{
  "real_minutes_per_game_day": 120,
  "tick_seconds": 10,
  "dropped_item_game_days": 2,
  "evolution": {
    "window_game_days": 7,
    "thresholds":     { "marked": 5, "path": 20, "footpath": 60, "trail": 150 },
    "hold_game_days": { "marked": 2, "path": 5, "footpath": 10, "trail": 20, "road": 120 }
  }
}
```

A missing file (or a missing key) means the defaults above; a file that does not parse stops the server at
startup.

**Tick.** The main game loop runs one tick every `tick_seconds`. A tick runs each scheduled job (area evolution
first; mob wandering and breeding later) with the current game time. Item decay runs each tick: an item a
player dropped goes after `dropped_item_game_days` (see `design/objects.md`). Jobs are idempotent with respect
to time: they compare stored timestamps against "now", so a late or skipped tick only delays a change, never
loses or doubles one.

**`time` command.** Shows the game day and hour, e.g. `It is mid-afternoon on day 14 (14:20).`
(The calendar's names — months, seasons, the day-zero event — are lore and stay open; see Open Questions.)

---

## Area Evolution

Every outdoor Area moves along the stages from `design/world-structure.md`:

```
Pristine → Marked → Path → Footpath → Trail → Road
```

### Traffic

- **Every arrival counts**, including one player walking back and forth. Pacing to beat down a trail is a
  legitimate way to make one.
- Each Area records its arrivals as counts per game hour, and `last_visited`.
- `recent_visits` = arrivals within the last **7 game days** (14 real hours). *Tunable.*
- Hours older than the window are dropped, so the record holds at most 168 entries (7 days × 24 hours) however
  busy the Area is.

### Moving forward (traffic)

On each tick, an Area whose `recent_visits` reaches the next stage's threshold advances one stage (so a burst of
traffic shows up as one stage per tick, not a jump). Sliding back, by contrast, applies every overdue step at once,
so downtime is caught up.

| To stage | Recent visits needed (*tunable*) |
|---|---|
| Marked | 5 |
| Path | 20 |
| Footpath | 60 |
| Trail | 150 |
| Road | — construction only |

**Traffic stops at Trail.** A Road requires construction with resources (a future feature). Until construction
exists, no Area reaches Road.

### Sliding back (neglect)

An Area falls one stage when its `recent_visits` stays **below half of its current stage's threshold** for that
stage's hold period. The gap between the forward threshold and the half-threshold keeps an Area from flickering
between two stages.

| From stage | Low-traffic hold before sliding back (*tunable*) | Real time at 2 h days |
|---|---|---|
| Marked | 2 game days | 4 h |
| Path | 5 | 10 h |
| Footpath | 10 | 20 h |
| Trail | 20 | 40 h |
| Road | 120 | 10 days |

Road's "half threshold" is half the Trail threshold (75 recent visits).

- The hold timer starts at the moment traffic dropped below the half-threshold (worked out from the hourly
  record, so it is exact even after downtime) and resets whenever traffic rises above it again or the stage
  changes.
- After a slide, the hold for the new, lower stage starts fresh.
- **Built roads are not a floor.** A Road slides back to Trail like any other stage, just much more slowly.
- **Roads need maintenance**, as in the real world. Designed with road construction: maintenance work resets (or
  lengthens) a Road's hold timer. Not implemented now.

**Coherence speeds reclaiming.** The hold period is divided by `1 + coherence / 100`, using the Area's zone
Coherence (0–100): Coherence 0 → normal speed, 100 → twice as fast. The other multipliers in
`design/world-structure.md` (ecological health, wet/dry, faction presence) wait until those values exist.

**Permanent-fixture floor.** An Area does not slide below the highest `minimum_stage` of its permanent fixtures
(a building holds its Area at Trail, a well at Footpath). Exception: a road fixture is not a floor (above).

### What players see

Until AI re-description exists, each stage above Pristine adds one line to the Area display, chosen per stage
(and later per biome), e.g.:

| Stage | Line (draft) |
|---|---|
| Marked | Footprints and broken stems show that someone has passed this way. |
| Path | A faint path threads through the growth here. |
| Footpath | A footpath of beaten earth runs through here. |
| Trail | A well-worn trail, wide enough for two abreast, runs through here. |
| Road | A built road runs through here. |

A stage change shows nothing special to people present; the next look shows the new line.

### Admin view

An admin/builder command (`areainfo`) shows the current Area's stage and since when, total and recent visits,
`last_visited`, visits still needed for the next stage, the slide-back limit and due time when traffic is low, the
fixture floor and the zone's Coherence. Each stage change is also written to the game log.

### Persistence

Per Area, in `data/save/state.json` (`area_evolution`): stage, when it was reached, total visits, the hourly
arrival record, `last_visited`, and the hold timer start. The clock anchor (`clock`) is saved there too. Areas not
in the save start Pristine with no history.

---

## Deferred

Explicitly out of scope for the first implementation (the world-structure design already defers most of these):

- Stride changes and graph refactoring on stage boundaries (`refactor_pending` stays unused).
- AI re-description of an Area on stage change.
- Degradable fixtures being reclaimed when an Area slides back (no plausibility rule is defined yet).
- Zone summaries (`human_pressure`, `most_evolved`, …).
- Road construction and maintenance.
- Day/night descriptions and lighting (the clock makes them possible).

## Open Questions

- **Calendar lore**: what is day zero (Firstfall's founding? the landing?), and does The Eye have named periods or
  seasons? The `time` command's wording depends on it.
- **Mob wandering, breeding, item decay**: later clock jobs, each with its own design pass.
