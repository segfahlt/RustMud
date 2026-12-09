//! Groups: players who travel and work together. The first member leads and
//! invites others. Groups last while their members stay connected; a server
//! restart ends them.

use super::*;

/// Groups are not saved: they last while their members stay connected.
#[derive(Debug, Default)]
pub struct Groups {
    next:    u32,
    of:      HashMap<u32, u32>,
    /// Members in order of joining; the first leads.
    members: HashMap<u32, Vec<u32>>,
    /// Who invited each player, by the invited player's client id.
    invites: HashMap<u32, u32>,
}

impl Groups {
    pub fn members_of(&self, client_id: u32) -> Vec<u32> {
        self.of.get(&client_id).and_then(|g| self.members.get(g)).cloned().unwrap_or_default()
    }

    pub fn together(&self, a: u32, b: u32) -> bool {
        a != b && self.of.get(&a).is_some_and(|g| self.of.get(&b) == Some(g))
    }

    fn join(&mut self, leader: u32, joiner: u32) {
        let group = *self.of.entry(leader).or_insert_with(|| { self.next += 1; self.next });
        let members = self.members.entry(group).or_default();
        if members.is_empty() {
            members.push(leader);
        }
        members.push(joiner);
        self.of.insert(joiner, group);
    }

    pub fn leads(&self, client_id: u32) -> bool {
        self.members_of(client_id).first() == Some(&client_id)
    }

    /// Takes a player out of their group, and any invitation to or from
    /// them. A group of one is no group.
    fn leave(&mut self, client_id: u32) -> Left {
        self.invites.retain(|to, from| *to != client_id && *from != client_id);
        let Some(group) = self.of.remove(&client_id) else { return Left::default() };
        let members = self.members.entry(group).or_default();
        let led = members.first() == Some(&client_id);
        members.retain(|&m| m != client_id);
        let left = members.clone();
        if left.len() < 2 {
            for m in &left {
                self.of.remove(m);
            }
            self.members.remove(&group);
            return Left { broken: true, new_leader: None, others: left };
        }
        Left { broken: false, new_leader: led.then(|| left[0]), others: left }
    }

    /// Moves a player's place in groups and invitations to a new connection.
    pub fn rekey(&mut self, from: u32, to: u32) {
        if let Some(g) = self.of.remove(&from) {
            self.of.insert(to, g);
            for m in self.members.get_mut(&g).into_iter().flatten().filter(|m| **m == from) {
                *m = to;
            }
        }
        if let Some(inviter) = self.invites.remove(&from) {
            self.invites.insert(to, inviter);
        }
        for inviter in self.invites.values_mut().filter(|i| **i == from) {
            *inviter = to;
        }
    }
}

/// What a player leaving did to their group.
#[derive(Debug, Default)]
struct Left {
    others:     Vec<u32>,
    /// Fewer than two remain, so the group is no more.
    broken:     bool,
    new_leader: Option<u32>,
}

fn name(state: &GameState, id: u32) -> String {
    state.players.get(&id).map_or_else(String::new, |p| p.core.name.clone())
}

impl GameState {
    /// Takes a player out of their group, telling the others; what needs the
    /// group (lessons) ends with it.
    pub(super) fn leave_group(&mut self, client_id: u32, why: &str) {
        self.end_sessions(client_id, why);
        let who = name(self, client_id);
        let left = self.groups.leave(client_id);
        let after = match (left.broken, left.new_leader) {
            (true, _) => " The group has broken up.".to_string(),
            (false, Some(lead)) => format!(" {} now leads the group.", name(self, lead)),
            _ => String::new(),
        };
        for m in left.others {
            self.push_outbox(m, format!("{{c}}{who} has left the group.{after}{{/}}\n"));
        }
    }
}

pub(super) fn cmd_group(args: &str, client_id: u32, state: &mut GameState) -> String {
    let mut words = args.split_whitespace();
    match (words.next(), words.next()) {
        (None, _) => group_list(client_id, state),
        (Some("invite"), Some(target)) => group_invite(target, client_id, state),
        (Some("accept"), None) => group_accept(client_id, state),
        (Some("leave"), None) => {
            if state.groups.members_of(client_id).is_empty() {
                return "You are not in a group.\n".to_string();
            }
            state.leave_group(client_id, "they left the group");
            "You leave the group.\n".to_string()
        }
        _ => "Usage: group, group invite <player>, group accept, group leave\n".to_string(),
    }
}

fn group_list(client_id: u32, state: &GameState) -> String {
    let members = state.groups.members_of(client_id);
    if members.is_empty() {
        let invite = state.groups.invites.get(&client_id)
            .map(|&from| format!(" {} has invited you: type 'group accept'.", name(state, from)))
            .unwrap_or_default();
        return format!("You are not in a group.{invite}\n");
    }
    let here = state.players.get(&client_id).map(|p| p.core.location);
    let mut out = "{W}Your group{/}\n".to_string();
    for (i, m) in members.iter().enumerate() {
        let Some(p) = state.players.get(m) else { continue };
        let lead = if i == 0 { " (leads)" } else { "" };
        let place = if Some(p.core.location) == here { "here" } else { "elsewhere" };
        out.push_str(&format!("  {}{lead}, {place}\n", p.core.name));
    }
    out
}

fn group_invite(target: &str, client_id: u32, state: &mut GameState) -> String {
    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("'{}' is not online.\n", escape_player_text(target));
    };
    if target_id == client_id {
        return "You are always in your own company.\n".to_string();
    }
    let members = state.groups.members_of(client_id);
    if members.first().is_some_and(|&lead| lead != client_id) {
        return format!("Only {} can invite people to this group.\n", name(state, members[0]));
    }
    if !state.groups.members_of(target_id).is_empty() {
        return format!("{} is already in a group.\n", name(state, target_id));
    }
    state.groups.invites.insert(target_id, client_id);
    let who = name(state, client_id);
    state.push_outbox(target_id, format!("{{c}}{who} invites you to join their group. Type 'group accept'.{{/}}\n"));
    format!("You invite {} to join your group.\n", name(state, target_id))
}

fn group_accept(client_id: u32, state: &mut GameState) -> String {
    let Some(&leader) = state.groups.invites.get(&client_id) else {
        return "Nobody has invited you to a group.\n".to_string();
    };
    if !state.players.contains_key(&leader) {
        state.groups.invites.remove(&client_id);
        return "Whoever invited you has gone.\n".to_string();
    }
    if !state.groups.members_of(client_id).is_empty() {
        return "You are already in a group. 'group leave' first.\n".to_string();
    }
    state.groups.invites.remove(&client_id);
    if !state.groups.members_of(leader).is_empty() && !state.groups.leads(leader) {
        return format!("{} no longer leads a group, so the invitation has lapsed.\n", name(state, leader));
    }
    state.groups.join(leader, client_id);
    let lead = leader;
    let who = name(state, client_id);
    for m in state.groups.members_of(client_id).into_iter().filter(|&m| m != client_id) {
        state.push_outbox(m, format!("{{c}}{who} joins the group.{{/}}\n"));
    }
    format!("You join {}'s group.\n", name(state, lead))
}


#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;

    const ASH: u32 = 1;
    const BO: u32 = 2;

    fn state() -> GameState {
        let mut s = make_state();
        s.add_player(ASH, "ash", "Ash", start_loc());
        s.add_player(BO, "bo", "Bo", start_loc());
        s
    }

    fn group(s: &mut GameState, who: u32, args: &str) -> String {
        execute(Command::Group(args.to_string()), who, s).0
    }

    fn told(s: &mut GameState, who: u32) -> String {
        s.take_outbox().into_iter().filter(|(id, _)| *id == who).map(|(_, t)| t).collect()
    }

    #[test]
    fn invite_accept_list_and_leave() {
        let mut s = state();
        assert!(group(&mut s, CLIENT, "").contains("You are not in a group."));
        assert_eq!(group(&mut s, CLIENT, "invite ash"), "You invite Ash to join your group.\n");
        assert!(told(&mut s, ASH).contains("Tester invites you"));
        assert!(group(&mut s, ASH, "").contains("Tester has invited you"));
        assert_eq!(group(&mut s, ASH, "accept"), "You join Tester's group.\n");
        assert!(told(&mut s, CLIENT).contains("Ash joins the group."));
        assert!(s.groups.together(CLIENT, ASH));
        let list = group(&mut s, ASH, "");
        assert!(list.contains("Tester (leads), here") && list.contains("Ash, here"), "{list}");

        assert_eq!(group(&mut s, ASH, "invite bo"), "Only Tester can invite people to this group.\n");
        group(&mut s, CLIENT, "invite bo");
        group(&mut s, BO, "accept");
        assert_eq!(s.groups.members_of(BO), vec![CLIENT, ASH, BO]);

        assert_eq!(group(&mut s, ASH, "leave"), "You leave the group.\n");
        assert!(told(&mut s, BO).contains("Ash has left the group."));
        assert!(!s.groups.together(CLIENT, ASH) && s.groups.together(CLIENT, BO));
    }

    #[test]
    fn the_leader_leaving_hands_on_the_lead() {
        let mut s = state();
        for (who, args) in [(CLIENT, "invite ash"), (ASH, "accept"), (CLIENT, "invite bo"), (BO, "accept")] {
            group(&mut s, who, args);
        }
        s.take_outbox();
        group(&mut s, CLIENT, "leave");
        assert!(told(&mut s, BO).contains("Tester has left the group. Ash now leads the group."));
        assert!(s.groups.leads(ASH));
        group(&mut s, BO, "leave");
        assert!(told(&mut s, ASH).contains("Bo has left the group. The group has broken up."));
    }

    #[test]
    fn an_invitation_lapses_when_the_inviter_follows_someone_else() {
        let mut s = state();
        group(&mut s, ASH, "invite bo");
        group(&mut s, CLIENT, "invite ash");
        group(&mut s, ASH, "accept");
        assert_eq!(group(&mut s, BO, "accept"), "Ash no longer leads a group, so the invitation has lapsed.\n");
        assert!(s.groups.members_of(BO).is_empty());
    }

    #[test]
    fn a_new_connection_keeps_the_group() {
        let mut s = state();
        group(&mut s, CLIENT, "invite ash");
        group(&mut s, ASH, "accept");
        group(&mut s, ASH, "invite bo");
        assert!(s.transfer_player(ASH, 7));
        s.remove_player(ASH);
        s.take_outbox();
        assert!(s.groups.together(CLIENT, 7));
        assert_eq!(group(&mut s, 7, ""), "{W}Your group{/}\n  Tester (leads), here\n  Ash, here\n");
    }

    #[test]
    fn a_group_of_one_is_no_group_and_logout_leaves() {
        let mut s = state();
        group(&mut s, CLIENT, "invite ash");
        group(&mut s, ASH, "accept");
        s.remove_player(ASH);
        assert!(s.groups.members_of(CLIENT).is_empty(), "the leader alone is not a group");
        assert!(told(&mut s, CLIENT).contains("Ash has left the group. The group has broken up."));
        assert_eq!(group(&mut s, CLIENT, "leave"), "You are not in a group.\n");
    }

    #[test]
    fn refusals() {
        let mut s = state();
        assert_eq!(group(&mut s, CLIENT, "invite nobody"), "'nobody' is not online.\n");
        assert_eq!(group(&mut s, CLIENT, "invite tester"), "You are always in your own company.\n");
        assert_eq!(group(&mut s, ASH, "accept"), "Nobody has invited you to a group.\n");
        group(&mut s, CLIENT, "invite ash");
        group(&mut s, ASH, "accept");
        assert_eq!(group(&mut s, BO, "invite ash"), "Ash is already in a group.\n");
        assert!(group(&mut s, CLIENT, "frobnicate").starts_with("Usage: group"));
    }
}
