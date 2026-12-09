# Character Creation

Status: **Implemented** (`src/creation.rs`, `src/appearance.rs`, `src/describe.rs`, `data/world/creation.json`) — flow, appearance, professions, stats, lockers and starting skills are live (`data/world/skills.json`).

---

## Overview

Character creation happens before the player enters the world. It establishes who they were on Earth and what they brought with them. It does not lock their future — the planet changes people. A military contractor can become a Synchronized mystic. A scientist can become a settler farmer. Profession is origin, not destiny.

Creation is seven steps:

1. **Name** — who are you?
2. **Appearance** — what do you look like?
3. **Profession** — what did you do on Earth?
4. **Stats** — point-buy for the six stats, with the profession's bonus shown (`design/player-stats.md`)
5. **Personal items** — what did you bring?
6. **What others notice** — a few facts the first description is written from (`skip` allowed)
7. **Description** — the AI writes it from all of the above; accept, retry, change the facts, or skip (`design/ai.md`)

After creation, the arrival narrative plays and they wake in the cryo-bay.

---

## Step 1 — Name

Standard name validation: 3–24 ASCII letters (A–Z) only, so lookalike letters from other alphabets cannot impersonate a name. Globally unique across all characters.

No title, no prefix. Just a name. The world will give them a reputation in time.

---

## Step 1b — Appearance

Built 2026-12-06 (`src/appearance.rs`). One sheet, filled in at random, that
the player changes line by line and closes with `done`:

```
=== What do you look like? ===
  1. Sex          female        (she/her)
  2. Age          34
  3. Height       average
  4. Build        lean
  5. Skin         olive
  6. Hair colour  dark brown
  7. Hair style   shoulder-length
  8. Eyes         grey
  9. Feature      (none)
```

- A number opens that line's choices; a number and a value sets it at once
  (`2 34`, `4 stocky`, `9 scar across the chin`). `random` rolls everything
  again. `back` from the profession list returns here.
- Sex is female, male or other, and sets the pronouns (she/her, he/him,
  they/them). Random rolls give only female or male; other is chosen.
- Age is 18 to 80. Feature is optional free text, up to 60 characters.
- Height, build, skin, hair colour, hair style and eyes drive no game logic,
  only the description, so they take any words up to 30 characters
  ("towering", "one blue, one green"). Their lists are suggestions, chosen
  by number, and what random rolls draw from. Brackets and colour codes are
  refused. Sex stays a fixed choice because it sets pronouns.
- `restart` at the summary keeps the appearance.
- Stored in the character file (`appearance`). It is the background for every
  AI-written description: the first one, and those written from
  `describe <facts>`, where the player's facts win. Characters made before
  this have none.

---

## Step 2 — Profession

What the player did on Earth. Determines:
- Starting skills (3–4 skills at novice-to-competent level)
- Starting gear in their locker (profession kit, Corporate-issued)
- Arrival flavor text variation (a soldier's pod is labeled differently than a scientist's)

Profession does **not** determine class, lock abilities, or restrict future development. It is a starting point with mechanical weight, not a cage.

### Profession List

---

#### Military / Security
*Corporate security contractor, discharged soldier, law enforcement — someone who spent their career pointing weapons at problems.*

**Starting skills:** Weapons (rifles), Combat (armed), Tactics, Physical Conditioning
**Locker contents:** Corporate-issue light armor, service rifle (limited ammo), combat knife, field rations ×5, Corporate employment contract (flimsy)
**Arrival note:** *Your transit agreement includes a security service clause. Report to Sergeant Okafor in The Receiving upon processing.*

---

#### Medical
*Ship medic, civilian doctor, trauma surgeon, field paramedic — someone who kept people alive professionally.*

**Starting skills:** Medicine, Diagnosis, Field Surgery, Pharmacology
**Locker contents:** Medical kit (standard), diagnostic scanner (basic), antiseptic supplies, surgical tools, reference data chip (Earth medical)
**Arrival note:** *The colony medical facility is understaffed. Your skills have been flagged as priority placement.*

---

#### Engineer / Technical
*Mechanical engineer, systems technician, electrician, fabricator — someone who makes things work and keeps them working.*

**Starting skills:** Fabrication, Electronics, Mechanical Repair, Systems Analysis
**Locker contents:** Tool kit (comprehensive), diagnostic multi-tool, schematics data chip, spare components (assorted), work gloves
**Arrival note:** *Engineering intake is in Bay 7. Bring your credentials chip — they'll want to see your certification rating.*

---

#### Scientist / Researcher
*Biologist, geologist, xenobiologist, physicist — here to study the planet, either for Corporate or independently.*

**Starting skills:** Analysis, Research Methodology, Field Collection, Identification
**Locker contents:** Sample collection kit, analytical scanner (basic), field journal (blank), specimen containers ×10, research data chip
**Arrival note:** *The Research Division has your name. Report to Dr. Vasquez after intake processing.*

---

#### Agricultural
*Farmer, botanist, agronomist, animal handler — the colony needs to eat, and Corporate knows it.*

**Starting skills:** Cultivation, Botany, Animal Handling, Biology
**Locker contents:** Seed kit (Earth varieties, sealed), cultivation tools, soil analyzer (basic), planting guide data chip, work clothes (durable)
**Arrival note:** *Agricultural processing is a separate queue from general intake. Look for the green markers.*

---

#### Extraction
*Miner, demolitions tech, driller, field geologist — Corporate's primary interest in this planet is what's under the ground.*

**Starting skills:** Mining, Geology, Explosives (basic), Heavy Equipment Operation
**Locker contents:** Geological survey kit, core drill bits ×6, safety gear (basic), rock hammer, survey data chip
**Arrival note:** *Extraction division intake is in the east yard. You'll be assigned a survey team.*

---

#### Trade / Commerce
*Merchant, broker, logistics coordinator, negotiator — saw an opportunity in a frontier economy with a captive market and took it.*

**Starting skills:** Barter, Appraisal, Social (persuasion), Logistics
**Locker contents:** Trade data chip (Earth commodity indices), personal credit chip (modest balance), ledger (blank), corporate directory, quality samples ×3 (Earth goods, trade value)
**Arrival note:** *Independent traders register with the Commerce Office in Building 4. Licensing fees apply.*

---

#### Underworld
*Smuggler, fixer, thief, mercenary, someone who didn't entirely volunteer for this trip.*

**Starting skills:** Stealth, Lockpicking, Streetwise, Fighting (unarmed/bladed)
**Locker contents:** Lockpick set (quality), concealed blade, fake credentials chip, emergency cash (physical, untraceable), worn jacket with hidden pockets
**Arrival note:** *Your transit manifest lists your profession as "logistics consultant." Keep it that way.*

---

#### Legal
*Lawyer, paralegal, arbitrator, notary — someone who reads the fine print, in a colony run on a charter.*

**Starting skills:** Law (contract), Negotiation, Investigation, Social (persuasion)
**Locker contents:** Legal reference data chip, printed copy of the Colonial Charter, notary's embossing seal, blank contract forms ×10, credit chip ×20
**Arrival note:** *The Colonial Magistrate is short of qualified counsel. Your bar registration has been forwarded to The Receiving.*

---

#### Manual / Unskilled Labor
*Dockhand, hauler, construction hand, cleaner — signed on for the passage and the work.*

**Starting skills:** Physical Conditioning, Hauling, Construction (basic), Scavenging
**Locker contents:** Work gloves, steel-toed work boots, pry bar, canvas satchel, ration bars ×3, labor assignment chit
**Arrival note:** *General labor reports to the work-assignment board in The Receiving. Shifts begin at first light.*

---

#### Civil Servant
*Clerk, administrator, inspector, registrar — the person behind the counter, now on the other side of it.*

**Starting skills:** Administration, Records, Bureaucracy, Social (etiquette)
**Locker contents:** Administrative tablet, official rubber stamp, binder of Colonial forms, Corporate directory, records data chip
**Arrival note:** *The Colonial Administration has a desk waiting for you in The Receiving. It is already behind on its paperwork.*

---

## Step 3 — Personal Items

Players choose **5 items** from the list below. These are Earth goods — carried across eighteen months of transit, stored in cryo alongside their owner. They are irreplaceable. No equivalent exists on the planet. No shop sells them. When they're gone, they're gone.

The choice is mechanical and narrative. A soldier who brought seeds and a photograph plays differently than one who brought two extra weapons and a lockpick set. The mix tells a story.

### Item List

**Weapons**
- `Hunting knife` — quality steel, full tang. Tool and weapon both.
- `Personal sidearm` — civilian model, Earth-manufactured. Comes with one spare magazine. Ammo is limited and cannot be resupplied locally.
- `Compound bow` — collapsible, silent. Arrows can be crafted from local materials once you know what you're doing.
- `Combat baton` — expandable, non-lethal. Security professionals favor these.

**Tools**
- `Multi-tool` — worn, reliable, seventeen functions. The good kind.
- `Climbing gear` — harness, cams, 30m of rope. Earth-spec, rated for serious terrain.
- `Survival kit` — fire starter, emergency blanket, water purification tablets, signal mirror.
- `Lock override kit` — commercial grade. Gets you through most Corporate-standard doors.

**Medical**
- `Personal medical kit` — beyond the basics. Wound closure, IV supplies, stronger analgesics than Corporate issues to everyone.
- `Stimulant pack` — emergency energy. Three doses. Not a long-term solution.
- `Prescription medication` — for a condition the player had on Earth. *(Pure roleplay. No game effect. Describe it yourself.)*

**Technology**
- `Knowledge data chip` — a specialty database from Earth. Choose the field when you select this item: engineering, biology, history, law, chemistry, etc. Skill reference bonus.
- `Encrypted personal comms unit` — allows private communication outside Corporate channels. Technically requires a license.
- `Quality hand scanner` — older model but better than the colony-issue equipment. Wider range, more accurate.
- `Personal recorder` — captures audio and video. Useful for documentation, evidence, or memory.

**Provisions**
- `Earth alcohol` — a bottle of something real. Trades extremely well. One use as a social lubricant, or keep it.
- `Earth food rations ×10` — familiar taste. Finite. More valuable than they sound after six weeks on colony rations.
- `Earth seeds (personal)` — something from home. Unlikely to survive local soil, but you brought them anyway. *(Primarily roleplay; potential crafting ingredient.)*

**Personal / Sentimental**
- `Family photograph` — physical print. No game effect. You write the description.
- `Musical instrument` — small enough to pack. Harmonica, travel guitar, hand drum. Social uses; can busk in the canteen.
- `Religious text or artifact` — physical, personal. Relevant to your faction alignment or purely personal. No game effect.
- `A letter` — written to you, or by you, unsent. No game effect. You write the description.
- `Lucky charm` — minor, persistent luck modifier. Or maybe it's just a rock. You've kept it this long.
- `Earth soil (sealed)` — a small container of dirt from a specific place. Entirely sentimental. Some people need to know they can still touch it.
- `Paper book` — actual paper. Rare enough to be remarkable. Choose the title; it may provide knowledge or social value.

---

## The Locker Scene

After the arrival narrative, the player is directed to their locker in Cargo Bay 3. The locker contains:

- Their **profession kit** (Corporate-issued, waiting for them)
- Their **5 personal items** (in the condition they packed them)
- A **transit manifest** (their name, profession, Corporate ID, and a brief note from the colony)
- A **standard-issue survival guide** (basic orientation pamphlet — links to in-game help system)

The locker description changes based on profession. A soldier's locker has a different feel than a scientist's. The personal items are listed with brief descriptions when the player looks at them — the photograph, the letter, the charm — giving the player a moment of quiet characterization before the world begins in earnest.

---

### Implementation (2026-12-06)

- Professions, kits, the personal-item list and the questions asked about personal items live in `data/world/creation.json`. The game refuses to start if any template named there is missing. Item templates are in `data/buildings/shuttle_perihelion.json`.
- Creation runs name → appearance → profession → stats (point-buy; `suggested` fills in a spread for the profession) → five personal items → a question for the items you describe yourself (photograph, letter, book title, …; `skip` keeps them plain) → what others notice (up to 300 characters of facts, as for `describe <facts>`; `skip` leaves the description to the appearance; added 2026-12-09) → the description, written by the AI there and then (`accept`, `retry`, `back` to the facts, `skip`; left out without AI) → a summary to confirm, with `back` to the description (to the facts without AI). At the description step `cancel` cancels, since nothing is typed there. `cancel` returns to the character list from any step except those where the player writes text (notable feature, item descriptions, what others notice), where it is taken as the text; nothing is written until the player confirms.
- The locker is the `cargo_locker` fixture in Cargo Bay 3, flagged `PERSONAL` and `CLOSEABLE`: every character sees and fills only their own, and it is closed at every login until they `open` it. Its contents are saved with the character (`locker` in the player file). `open locker`, `look in locker`, `get <item>|all from locker`, `put <item> in locker`.
- The transit record (`examine record`) carries the character's name, profession, Corporate ID, locker number and arrival note. The arrival note is also shown when the character is created.
- Every new character wakes wearing a ship suit (`worn_at_start`), and every locker gets colony-issue boots (`every_locker`) on top of the profession kit. Each profession's kit includes something to wear on the body: armor, scrubs, coveralls, a jacket or a suit.
- The knowledge data chip's field is picked from a fixed list (`choices` in creation.json: Medicine, Engineering, Electronics, Biology, Agriculture & Botany, Geology & Mining, Chemistry, Physics, Law, History, Economics & Trade, Military Tactics) and stored on the item as the `field` property, so the skill system can grant its reference bonus later. It has no game effect yet.
- Profession is stored on the character file. Its starting skills (`data/world/skills.json`) are granted when the character is created.
- Characters created before this have no profession and an empty locker.

---

## The Walk to The Receiving

From the cargo bay, the player moves through the ship toward the disembarkation ramp. This is a short linear sequence — three or four rooms — designed to show them the ship, other passengers (background NPCs), and build tension before the planet.

Key moment: **the top of the ramp**. The player exits the ship's controlled environment and sees Firstfall and the sky for the first time. The Eye is visible. The air smells wrong. The room description here should be one of the most carefully written in the game.

From the ramp, a path leads to The Receiving. The walk is short but exposed — a first taste of the planet's light and atmosphere before the shelter of the base.

---

## Open Questions

- What do Legal and Civil Servant characters do in play? (Added 2026-12-06 with no mechanics yet: contracts, claims, magistrate hearings, permits and records are candidates.)
- Do professions have associated faction affinities? (Military → Corporate leaning, Underworld → Settler leaning, etc.) Soft, not locked.
- Character description & appearance: **Implemented** (`src/appearance.rs`, `src/describe.rs`, AI-drafted at creation and editable in play).
- Can players have multiple characters per account? (Yes — established. Different profession, different personal items, different story.)
- Do personal item choices affect anything beyond the starting inventory? (Reputation, faction first impressions?)
- Confirmation screen: **Implemented** (`Step::Confirm` shows a summary before finalizing).
- How does the profession skill set interact with the broader skill system once it's designed?
