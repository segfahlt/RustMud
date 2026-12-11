# Player Stats

Status: **Draft** (2026-12-08). Build step 1 is in the game (2026-12-08): the
six stats, point-buy and profession bonuses in creation, `pointbuy` for older
characters, HP and stamina from CON, saving, GMCP, `score` and `stat`. Not yet:
stat growth and Conditioning in the vitals (they come with skills), Focus (with
Attunement), and any effect of the Eye stats, which are stored and shown at
their starting values.
Skills, which carry progression, are in `design/skills.md`.

---

## Summary

- Six familiar stats (Strength, Dexterity, Constitution, Intelligence,
  Wisdom, Charisma), set at creation by point-buy plus a profession bonus.
- **No character level and no experience ladder.** A character grows through
  skills (`design/skills.md`). Stats rise slowly as a side effect of using the
  skills that lean on them, up to caps.
- Vitals: hit points and stamina for everyone, Focus once a character is
  attuned.
- Stats unique to The Eye: **Attunement**, **Exposure**, **Friction**,
  **Composure** and **Scrutiny**, taken from the lore (`lore/coherence-field.md`,
  `planning/theme-lore.md`).
- `score` shows it all.

Every number below is a starting proposal. They live in one data file
(`data/world/stats.json`) so they can be tuned without code changes.

---

## Why no levels

Progression is skills and crafting (`memory/design_progression.md`). A level
number invites grinding for the number; skills reward doing things. A veteran
surgeon-scavenger and a veteran gunsmith-tracker both count as "fully grown"
but play differently, because the skill cap makes each character choose.

---

## Primary stats

| Stat | Short | Governs |
|------|-------|---------|
| Strength | STR | Melee damage, carrying capacity, hauling, mining, forcing things |
| Dexterity | DEX | Accuracy, defense, stealth, lockpicking, fine work (surgery, electronics) |
| Constitution | CON | Hit points, stamina, resistance to toxins and coherence **Exposure** |
| Intelligence | INT | Technical and scientific skills, analysis, most crafting quality |
| Wisdom | WIS | Perception, tracking, field sense (how fast **Attunement** grows), **Composure** |
| Charisma | CHA | Persuasion, bargaining, NPC reactions, leadership |

**Scale:** 3 to 20. The modifier is `(stat - 10) / 2`, rounded down: 10 gives
+0, 14 gives +2, 8 gives -1. This is the D&D scale players already know.

### At creation: point-buy plus profession

Character creation gains a **Stats** step after the profession step.

- Every stat starts at 8. The player spends **27 points** to raise them, up to
  15 before bonuses. Costs follow the familiar table: 9 costs 1, 10 costs 2,
  11 costs 3, 12 costs 4, 13 costs 5, 14 costs 7, 15 costs 9.
- The profession then adds **+2 and +1**:

| Profession | +2 | +1 |
|------------|----|----|
| Military / Security | CON | STR |
| Medical | WIS | DEX |
| Engineer / Technical | INT | DEX |
| Scientist / Researcher | INT | WIS |
| Agricultural | CON | WIS |
| Extraction | STR | CON |
| Trade / Commerce | CHA | INT |
| Underworld | DEX | CHA |
| Legal | INT | CHA |
| Manual / Unskilled Labor | STR | CON |
| Civil Servant | CHA | WIS |

- A `suggested` choice fills in a sensible spread for the profession, so
  nobody has to learn point-buy to start playing.

Highest possible at creation: 17. Spending all 27 points gives a total
between 69 (three 15s, three 8s) and 75 (three 12s, three 13s), so a new
character's six stats add up to 72–78 with the profession bonus.

### Growth

Stats never rise from a level-up. They rise from use:

- Each skill names one or two governing stats (`design/skills.md`).
- When a skill gains, its governing stat has a chance to gain 1 point. For a
  skill with two governing stats, one of the two is picked at random.
- **Low stats rise easily, high ones slowly** (decided 2026-12-09). The chance
  falls with the square of the distance to 20. Proposed:
  `6% × ((20 − stat) ÷ 10)²`, with the 6% and the exponent in `stats.json`:

  | Stat now | Chance per skill gain | Skill gains needed on average |
  |----------|-----------------------|-------------------------------|
  | 8 → 9 | 8.6% | about 12 |
  | 10 → 11 | 6.0% | about 17 |
  | 12 → 13 | 3.8% | about 26 |
  | 14 → 15 | 2.2% | about 46 |
  | 16 → 17 | 1.0% | about 104 |
  | 17 → 18 | 0.54% | about 185 |
  | 18 → 19 | 0.24% | about 417 |
  | 19 → 20 | 0.06% | about 1,667 |

  A skill gain is 0.1 points, so taking skills from the starting 100 points
  to the 700 cap is about 6,000 gains: a strong stat reaches 18 or 19 over a
  long career, and 20 is rare.
- **Caps:** no stat above 20, and the six together no higher than **90**
  (12 to 18 above where a character starts). A soldier ends up strong and tough, not good
  at everything.
- Each stat has a direction, like skills: **raise**, **lower** or **lock**
  (`stat <name> raise|lower|lock`). At the total cap, a gain in a raising stat
  takes a point from a lowering stat; with nothing set to lower, there is no
  gain. Default: all raise.

---

## Vitals

| Vital | Proposed maximum | Recovers | Notes |
|-------|------------------|----------|-------|
| Hit points (HP) | 20 + 4 × CON + Conditioning ÷ 2 | Rest, sleep, food, medicine | Today's `health`/`max_health` become this |
| Stamina | 50 + 3 × CON + Conditioning ÷ 2 | Quickly at rest | Spent by moving under load, fighting, hard work |
| Focus | 10 + 2 × WIS + Attunement ÷ 2 | Rest, meditation in calm places | **Hidden until Attunement reaches the early stage** |

Conditioning is a skill (`design/skills.md`) raised by exertion: travel,
heavy loads, fighting, surviving harsh areas. So a character who lives in the
bush gets tougher than one who stays in Firstfall, with no level involved.

Examples: CON 10 with no Conditioning gives 60 HP; CON 16 with Conditioning 100
gives 134.

### Derived numbers (used by combat and encumbrance, built with them)

- **Defense:** 10 + DEX modifier + armour.
- **Initiative:** DEX modifier + Tactics bonus.
- **Carrying capacity:** built 2026-12-09: 20 kg + 3 kg × STR + 0.2 kg per
  point of Hauling, against weights per class (`carrying` in
  `data/world/stats.json`; `design/objects.md`, "Weight / Encumbrance").

---

## Stats unique to The Eye

These come from the lore, not from D&D. All run from 0 to 100.

### Attunement

Long-term integration with the coherence field (`lore/coherence-field.md`).

- **Rises** with time in high-coherence areas, handling relics, surviving
  coherence events and exploring ruins. WIS speeds it.
- **Stages:** unattuned (0–9), early (10–39), developed (40–74), high (75–100),
  matching the lore's early, developed and high attunement.
- **Gives:** field sense and Focus at early; residual impressions and relic
  use at developed; psionic abilities at high.
- **Costs:** at high Attunement "something looks back". It raises Scrutiny and
  makes Exposure events stranger. It does not fall on its own.
- It is its own path of growth and does **not** count against the skill cap.

### Exposure

A short-term dose of coherence, like radiation.

- **Rises** while in dense areas, faster the denser the area. CON resists it.
- **Falls** steadily away from dense areas and with rest.
- **Effects** as it climbs: disorientation (wrong-way moves, garbled exits),
  then damage, then collapse.
- Exposure is the danger; Attunement is the slow change it causes. Surviving
  high Exposure is one way Attunement grows.

### Friction

How foreign a character is to the ecosystem. From `planning/theme-lore.md`:
humans are "the wrong frequency", and the more bonded a person is, the less
friction they generate.

- **Starts** high (80) for a new arrival.
- **Falls** with Attunement and symbiont bonding.
- **Rises** while using Earth technology that is "loud" to the field:
  firearms, engines, powered tools.
- **Effects:** how readily creatures notice and attack. A low-Friction
  character is low-priority to the planet, which makes "becoming less foreign"
  a way to play.

### Composure

Psychological stability. The Perihelion skeleton crew's logs are about losing
it.

- **Falls** with deaths (yours and others' nearby; see `design/death.md`),
  coherence events, high Exposure and high Attunement.
- **Recovers** with rest in safe places, company, food and drink. WIS helps.
- **Effects** at low values: shaky hands (worse fine work), misheard speech,
  false room lines. At zero, the character breaks down and must recover.

### Scrutiny (hidden)

How much the Corporation is watching a character. Not shown in `score`;
players learn of it through how Corporate NPCs treat them.

- **Rises** with Attunement, relic use, entering restricted places, and
  actions against Corporate.
- **Falls** slowly with time and with favours for Corporate.
- **Effects:** feeds Corporate faction standing (`memory/design_progression.md`).

---

## `score`

```
Ash Varga                                   Engineer / Technical
---------------------------------------------------------------
STR 12 (+1)   DEX 14 (+2)   CON 13 (+1)
INT 17 (+3)   WIS 10 (+0)   CHA  9 (-1)       Stat total  75 / 90

Hit points   72 / 72        Stamina   89 / 89
Attunement    3  unattuned
Exposure      0             Composure  80 / 100
Friction     80
```

Focus appears once the character is attuned. `score` takes no arguments; the
skill list is `skills` (`design/skills.md`).

---

## Data and saving

- `CharacterSave` gains the stats, their directions, the vitals and the Eye
  stats, all with `#[serde(default)]` so existing saves load. A character from
  before stats existed gets 10 in every stat and the profession bonus, and is
  offered a one-time point-buy on next login.
- Characters today have 100 maximum HP (`GameState::add_player`). On the
  move to the formulas, current health is scaled to the new maximum
  (`health × new_max / old_max`), so 100 of 100 becomes 60 of 60, never 100
  of 60. The healing amounts in item data (`health_restore`, 10 to 60 today)
  need checking against the smaller pools.
- `data/world/stats.json` holds every number above: point-buy costs and
  budget, profession bonuses, caps, the growth chance, vital formulas and
  stage thresholds. The game refuses to start if it is invalid, like
  `creation.json`.
- GMCP: `Char.Vitals` gains stamina and, once visible, Focus; `Char.Status`
  gains the stats. Both already exist (`design/gmcp.md`).

---

## Build order

1. **Stats and `score`:** the six stats, point-buy and profession bonuses in
   creation, the one-time point-buy for existing characters, HP and stamina
   maximums from the formulas, saving, GMCP, `score`, `stat <name>
   raise|lower|lock`.
2. **Skills** (`design/skills.md`), which brings stat growth and Conditioning.
   Built 2026-12-09 (`src/game/training.rs`): a stat set to lower gives way
   only down to the point-buy base (8), and gives way from the highest
   lowering stat first. Conditioning adds 0.5 HP and 0.5 stamina per point,
   rounded down (`vitals.hp_per_conditioning`, `stamina_per_conditioning`).
3. **The Eye stats with effects**, once areas have coherence density:
   Exposure and Attunement first, then Friction (with creature aggression),
   Composure, Scrutiny.
4. **Derived combat numbers** with the combat loop.

---

## Open questions

- Point-buy at 27, or a smaller budget so profession matters more?
- Should stats ever fall without the player choosing (injury, age, extreme
  Exposure)?
- Composure is kept (decided 2026-12-08). How strong should its effects be:
  only in the text, or real mechanical failures at low values?
- Does Friction belong to the player alone, or also to what they carry, so a
  quiet character with a rifle still draws attention?
