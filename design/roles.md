# Roles and Permissions

Decided 2026-12-09: standard role-based access control. The code defines a
fixed list of **permissions**; **roles** are made and changed at runtime, each
a name and a set of permissions; characters hold any number of roles.

## Permissions (fixed, in code)

One permission for each thing that needs guarding. The code checks them by
name, so a new guarded command arrives with its permission.

| Permission     | Guards |
|----------------|--------|
| `set`          | `set <player> <attribute> <value>` |
| `teleport`     | `teleport` / `goto` |
| `shutdown`     | `shutdown`, `reboot refresh` (resets players) |
| `reboot`       | `reboot` |
| `build`        | `ofind`, `mobgen`, `areainfo`; later in-game building |
| `events`       | the event log |
| `see_hidden`   | room numbers and other details players don't see |
| `ai_unlimited` | no per-player limits on AI descriptions |
| `roles`        | the `role` command: make, change and grant roles |

Planned with their commands: `mute`, `kick` (moderation), `snoop` (watching a
player).

## Roles (data, at runtime)

A role is a name and a set of permissions, kept in `data/world/roles.json`
and changed in the game:

```
role                         list the roles and their permissions
role perms                   list every permission
role create <role>
role delete <role>
role grant <role> <perm>     add a permission to a role
role revoke <role> <perm>
role assign <player> <role>  give a character a role
role remove <player> <role>
role who <role>              who holds it (online and offline)
```

A character's permissions are everything their roles allow, combined. Changes
take effect at once, for players online and off.

Starting roles, made when the file does not exist yet:

| Role      | Permissions |
|-----------|-------------|
| `admin`   | all |
| `dev`     | `reboot`, `events`, `see_hidden`, `build`, `ai_unlimited` |
| `builder` | `build`, `see_hidden` |

## Safety

- **Owner is built in.** The `owner` role holds every permission, including
  any added later. It is not in `roles.json`, cannot be edited, deleted,
  assigned or removed with `role`, so nobody can lock the owner out. The first
  character created on a server is the owner, and its account is recorded in
  `data/state/owner.json`. If the owner character is deleted, the owning
  account's next character is the owner again; nobody else's ever is. When
  the characters or the record cannot be read, no new character is owner.
  A record naming an account that no longer exists (after a wipe) is
  ignored, so the first character after a wipe owns the server again. An
  older server whose owner predates the record gets one at startup, unless
  several accounts hold the owner role; then it must be written by hand.
- **No climbing.** A player can grant or revoke a permission, and change,
  assign, remove or delete a role, only if they hold every permission
  involved themselves: the permission, and all of the role's. A role manager
  without `shutdown` cannot hand it out, nor weaken a role that has it.
- **No self-lockout by accident:** removing a role from yourself works, but the
  owner role cannot be removed.
- **Logged:** every role change is written to the server log with who made it.

## Storage

- `data/world/roles.json`: the roles (not the owner). Committed with the
  other world files; changes made with `role` are committed like any world
  edit.
- Each character file holds `roles`, a list of role names. Deleting a role
  takes it from every character, online and in their files, so a later role
  of the same name is never inherited; any left over are dropped at login.
- A permission in `roles.json` that the code no longer has is skipped with a
  warning, so removing one never stops the server from starting.
- Older character files held `permissions` (player, remort, builder,
  monitor, dev, admin). They are converted on load: admin becomes owner, dev
  becomes dev, builder becomes builder; the rest are dropped (remort and
  monitor were never used).
