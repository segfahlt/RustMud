# RustMud Coloring Rules

Status: **Active** — standard `{tag}` color palette for commands, help pages, and UI output.

All output uses RustMud's `{tag}` codes (`src/color.rs`), which are stripped cleanly when a client has color disabled (`colorize(text, false)`). **Never** embed raw ANSI escape codes, and **always** run player-typed text through `escape_player_text()`.

> **Note:** Narrative **room/area descriptions** follow `.agents/skills/room-building/SKILL.md` (Rule 14: no inline color codes in static prose descriptions). Coloring rules apply to **UI, headers, lists, help pages, status output, alerts, and feedback**.

---

## Standard Palette

| Role | Tag | Use For |
|------|-----|---------|
| Title / primary header | `{W}` | Screen titles (`Available commands`, `Characters`, command name in `help <cmd>`) |
| Section / category header | `{Y}` | Category names (`Movement`, `Items`, `Info`, `Admin`), table headers |
| Rule / separator / dim | `{K}` | `─` box-drawing lines, muted labels (`acct:`, `roles:`), aliases, offline/secondary values, footer hints |
| Command / item / online name | `{C}` | Command names, object template IDs, online player names, NPC teacher names |
| Labels / keys | `{c}` | `Usage:`, `Aliases:`, `Example:`, `Examples:`, `See also:`, `Filters:` |
| Option flags / perm tags | `{y}` | `-flag`, `-cat`, `-mat`, `-slot`, `[build]`, `[set]`, `[roles]`, `[shutdown]` |
| Success / positive / online | `{G}` | Completed actions (`blaze` done, skill gains, `online` status) |
| Warning / alert | `{Y}` / `{y}` | `[EVENT]` alerts, admin notices, confirm prompts |
| Error / destructive | `{R}` | Delete warnings, unreadable files, fatal states |

---

## Layout Rules

1. **Pad before coloring.** Never pass `{tag}`-wrapped strings to `{:<N}` — compute padding on the plain character count first so columns stay aligned.
2. **Keep visible lines ≤ 80 columns.** Measure width after `colorize(text, false)`.
3. **Standard separators.** Use `─` (U+2500) in `{K}` for headers and category dividers.
4. **Highlight flags and permissions.** Admin/builder flags (`[build]`, `[set]`, etc.) and CLI switches (`-flag`, `-cat`, etc.) should always use `{y}` so they pop out when scanning.
5. **Keep help pages scannable.** Every `help <cmd>` page gets:
   - `{W}<name>{/} {K}[<Category>]{/}` header + `{K}─...{/}` rule
   - `{c}Usage:{/}`, `{c}Aliases:{/}` (when present)
   - Cyan labels on `Filters:`, `Examples:`, `Example:`, `See also:`
   - Yellow option switches (`-flag`, `-cat`, `-mat`, `-slot`)
