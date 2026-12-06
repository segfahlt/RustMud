/// Turns a raw client byte stream into input lines.
///
/// Telnet clients interleave option negotiation (IAC sequences) with text, and
/// some send bytes that are not valid UTF-8. Reading with `lines()` would end
/// the connection on either, and would buffer an unterminated line without
/// bound. This decoder strips telnet commands, decodes text lossily, and caps
/// line length so one client cannot grow gateway memory.
pub const MAX_LINE: usize = 1024;

const IAC:  u8 = 255;
const SB:   u8 = 250;
const SE:   u8 = 240;
const WILL: u8 = 251;
const WONT: u8 = 252;
const DO:   u8 = 253;
const DONT: u8 = 254;
/// Negotiate About Window Size (RFC 1073).
pub const NAWS: u8 = 31;
/// Sent by the gateway on connect: asks the client to report its window size.
pub const DO_NAWS: [u8; 3] = [IAC, DO, NAWS];
/// Generic MUD Communication Protocol: JSON messages beside the text, read by
/// client mappers and status panes.
pub const GMCP: u8 = 201;
/// Sent by the gateway on connect: offers GMCP; a client that wants it answers DO.
pub const WILL_GMCP: [u8; 3] = [IAC, WILL, GMCP];
/// A subnegotiation longer than this is not one we read; its bytes are dropped.
const MAX_SUB: usize = 64;
/// GMCP messages from clients are short (hello, supported packages); longer ones are dropped.
const MAX_GMCP_SUB: usize = 4096;

/// What a client said about GMCP, in the order it said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GmcpIn {
    /// The client agreed to (true) or refused or ended (false) GMCP.
    Enabled(bool),
    Message { name: String, data: String },
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Data,
    Iac,
    Option,
    Sub,
    SubIac,
}

#[derive(Debug, Default)]
pub struct LineDecoder {
    state:  State,
    verb:   u8,
    line:   Vec<u8>,
    sub:    Vec<u8>,
    /// Set when a subnegotiation outgrew its limit, so its truncated bytes are not read.
    sub_overflow: bool,
    window: Option<(u16, u16)>,
    gmcp:   Vec<GmcpIn>,
}

impl LineDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes and returns every line completed by them.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in bytes {
            match self.state {
                State::Data => match b {
                    IAC   => self.state = State::Iac,
                    b'\n' => out.push(self.take_line()),
                    b'\t' => self.push(b' '),
                    0x08 | 0x7F => self.erase(),
                    // Other control bytes (ESC starts raw ANSI sequences) never reach the game.
                    0..=0x1F => {}
                    _     => self.push(b),
                },
                State::Iac => {
                    self.state = match b {
                        WILL | WONT | DO | DONT => { self.verb = b; State::Option }
                        SB  => { self.sub.clear(); self.sub_overflow = false; State::Sub }
                        _   => State::Data,
                    };
                }
                State::Option => {
                    if b == GMCP {
                        match self.verb {
                            DO   => self.gmcp.push(GmcpIn::Enabled(true)),
                            DONT => self.gmcp.push(GmcpIn::Enabled(false)),
                            _    => {}
                        }
                    }
                    self.state = State::Data;
                }
                State::Sub    => if b == IAC { self.state = State::SubIac } else { self.push_sub(b) },
                State::SubIac => match b {
                    SE  => { self.end_sub(); self.state = State::Data }
                    IAC => { self.push_sub(IAC); self.state = State::Sub }
                    _   => self.state = State::Sub,
                },
            }
        }
        out
    }

    /// The latest window size (width, height) the client reported, once.
    pub fn take_window_size(&mut self) -> Option<(u16, u16)> {
        self.window.take()
    }

    /// GMCP events since the last call.
    pub fn take_gmcp(&mut self) -> Vec<GmcpIn> {
        std::mem::take(&mut self.gmcp)
    }

    fn push_sub(&mut self, b: u8) {
        let limit = if self.sub.first() == Some(&GMCP) { MAX_GMCP_SUB } else { MAX_SUB };
        if self.sub.len() < limit {
            self.sub.push(b);
        } else {
            self.sub_overflow = true;
        }
    }

    fn end_sub(&mut self) {
        if let [NAWS, w1, w2, h1, h2] = self.sub[..] {
            self.window = Some((u16::from_be_bytes([w1, w2]), u16::from_be_bytes([h1, h2])));
        }
        if let [GMCP, payload @ ..] = &self.sub[..]
            && !self.sub_overflow
        {
            let text = String::from_utf8_lossy(payload);
            let (name, data) = text.split_once(' ').unwrap_or((&text, ""));
            if !name.is_empty() {
                self.gmcp.push(GmcpIn::Message { name: name.to_string(), data: data.trim().to_string() });
            }
        }
        self.sub.clear();
    }

    /// Returns the unterminated line still buffered, if any. Called when the
    /// client disconnects so a final line without a newline is not lost.
    pub fn finish(&mut self) -> Option<String> {
        if self.line.is_empty() {
            None
        } else {
            Some(self.take_line())
        }
    }

    /// Clients in character mode send BS/DEL instead of editing the line locally.
    fn erase(&mut self) {
        while let Some(b) = self.line.pop() {
            if b & 0xC0 != 0x80 {
                break;
            }
        }
    }

    fn push(&mut self, b: u8) {
        if self.line.len() < MAX_LINE {
            self.line.push(b);
        }
    }

    fn take_line(&mut self) -> String {
        let line = String::from_utf8_lossy(&self.line).into_owned();
        self.line.clear();
        line
    }
}

/// Frames one GMCP message for the wire: `IAC SB GMCP <name> <data> IAC SE`,
/// with no space when there is no data. No IAC escaping is needed: byte 255
/// never occurs in UTF-8 text.
pub fn gmcp_frame(name: &str, data: &str) -> Vec<u8> {
    let gap: &[u8] = if data.is_empty() { b"" } else { b" " };
    [&[IAC, SB, GMCP][..], name.as_bytes(), gap, data.as_bytes(), &[IAC, SE][..]].concat()
}

/// What the gateway does with a GMCP message from a client.
#[derive(Debug, PartialEq, Eq)]
pub enum GmcpRoute {
    /// Negotiation the gateway keeps for itself (`Core.Supports.*`, `Core.KeepAlive`).
    Gateway,
    /// `Core.Hello`: identifies the client; logged.
    Hello,
    /// `Core.Ping`: answered straight away.
    Ping,
    /// Everything else is a request for the game.
    Game,
}

pub fn gmcp_route(name: &str) -> GmcpRoute {
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "core.hello" => GmcpRoute::Hello,
        "core.ping"  => GmcpRoute::Ping,
        n if n.starts_with("core.") => GmcpRoute::Gateway,
        _            => GmcpRoute::Game,
    }
}

/// The GMCP packages a client asked for (`Core.Supports.*`). Each entry is a
/// lowercase package name such as "room" or "char.vitals"; supporting a package
/// covers its messages ("room" covers "Room.Info").
#[derive(Debug, Default, Clone)]
pub struct GmcpSupport {
    pub enabled: bool,
    packages:    std::collections::BTreeSet<String>,
}

/// A client listing more packages than this is not a real client.
const MAX_GMCP_PACKAGES: usize = 64;

impl GmcpSupport {
    /// Applies one client event. Returns true when the client may now receive
    /// messages it could not before, so the game should send current state again.
    pub fn apply(&mut self, event: &GmcpIn) -> bool {
        match event {
            GmcpIn::Enabled(on) => {
                let gained = *on && !self.enabled;
                self.enabled = *on;
                if !on {
                    self.packages.clear();
                }
                gained && !self.packages.is_empty()
            }
            GmcpIn::Message { name, data } => {
                let action = name.to_ascii_lowercase();
                let action = action.as_str();
                if !matches!(action, "core.supports.set" | "core.supports.add" | "core.supports.remove") {
                    return false;
                }
                let Ok(list) = serde_json::from_str::<Vec<String>>(data) else { return false };
                let had = self.packages.clone();
                if action == "core.supports.set" {
                    self.packages.clear();
                }
                for entry in list.iter().take(MAX_GMCP_PACKAGES) {
                    let package = entry.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                    if package.is_empty() {
                        continue;
                    }
                    if action == "core.supports.remove" {
                        self.packages.remove(&package);
                    } else if self.packages.len() < MAX_GMCP_PACKAGES {
                        self.packages.insert(package);
                    }
                }
                self.enabled && self.packages.iter().any(|p| !had.contains(p))
            }
        }
    }

    /// Whether the client asked for anything beyond the always-on `Core`.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.packages.is_empty()
    }

    /// Whether a message such as "Room.Info" may go to this client.
    pub fn allows(&self, message: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let message = message.to_ascii_lowercase();
        if message.starts_with("core.") {
            return true;
        }
        let mut prefix = message.as_str();
        loop {
            if self.packages.contains(prefix) {
                return true;
            }
            match prefix.rfind('.') {
                Some(i) => prefix = &prefix[..i],
                None    => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gmcp_sub(text: &str) -> Vec<u8> {
        [&[IAC, SB, GMCP][..], text.as_bytes(), &[IAC, SE][..]].concat()
    }

    #[test]
    fn reads_gmcp_agreement_and_messages() {
        let mut d = LineDecoder::new();
        let mut input = vec![IAC, DO, GMCP];
        input.extend(gmcp_sub(r#"Core.Hello {"client":"smudgy","version":"0.5.8"}"#));
        input.extend(gmcp_sub(r#"Core.Supports.Set ["Char 1","Room 1"]"#));
        input.extend(b"look\n");
        assert_eq!(d.feed(&input), vec!["look"], "GMCP never reaches the game as text");
        assert_eq!(d.take_gmcp(), vec![
            GmcpIn::Enabled(true),
            GmcpIn::Message { name: "Core.Hello".into(), data: r#"{"client":"smudgy","version":"0.5.8"}"#.into() },
            GmcpIn::Message { name: "Core.Supports.Set".into(), data: r#"["Char 1","Room 1"]"#.into() },
        ]);
        assert!(d.take_gmcp().is_empty(), "reported once");
    }

    #[test]
    fn a_refusal_and_other_options_are_told_apart() {
        let mut d = LineDecoder::new();
        d.feed(&[IAC, DONT, GMCP, IAC, DO, NAWS, IAC, WILL, GMCP]);
        assert_eq!(d.take_gmcp(), vec![GmcpIn::Enabled(false)]);
    }

    #[test]
    fn an_oversized_gmcp_message_is_dropped_whole() {
        let mut d = LineDecoder::new();
        let big = format!("Core.Supports.Set [\"{}\"]", "x".repeat(MAX_GMCP_SUB));
        d.feed(&gmcp_sub(&big));
        assert!(d.take_gmcp().is_empty());
        d.feed(&gmcp_sub("Core.Ping"));
        assert_eq!(d.take_gmcp(), vec![GmcpIn::Message { name: "Core.Ping".into(), data: String::new() }]);
    }

    #[test]
    fn gmcp_frame_wraps_name_and_data() {
        assert_eq!(gmcp_frame("Room.WrongDir", "\"north\""), gmcp_sub("Room.WrongDir \"north\""));
        assert_eq!(gmcp_frame("Core.Ping", ""), gmcp_sub("Core.Ping"), "no trailing space without data");
    }

    #[test]
    fn support_is_active_only_with_packages_beyond_core() {
        let mut g = GmcpSupport::default();
        g.apply(&GmcpIn::Enabled(true));
        assert!(!g.is_active());
        g.apply(&GmcpIn::Message { name: "Core.Supports.Set".into(), data: r#"["Room 1"]"#.into() });
        assert!(g.is_active());
        g.apply(&GmcpIn::Enabled(false));
        assert!(!g.is_active());
    }

    #[test]
    fn client_messages_are_routed_by_name() {
        assert_eq!(gmcp_route("Core.Supports.Set"), GmcpRoute::Gateway);
        assert_eq!(gmcp_route("core.keepalive"), GmcpRoute::Gateway);
        assert_eq!(gmcp_route("Core.Hello"), GmcpRoute::Hello);
        assert_eq!(gmcp_route("CORE.PING"), GmcpRoute::Ping);
        assert_eq!(gmcp_route("Char.Items.Inv"), GmcpRoute::Game);
        assert_eq!(gmcp_route("External.Discord.Hello"), GmcpRoute::Game);
    }

    fn msg(name: &str, data: &str) -> GmcpIn {
        GmcpIn::Message { name: name.into(), data: data.into() }
    }

    #[test]
    fn supported_packages_decide_what_is_sent() {
        let mut s = GmcpSupport::default();
        assert!(!s.allows("Room.Info"), "nothing before GMCP is agreed");
        assert!(!s.apply(&GmcpIn::Enabled(true)), "no packages yet, nothing to resend");
        assert!(s.allows("Core.Goodbye"), "Core is always allowed");
        assert!(!s.allows("Room.Info"));
        assert!(s.apply(&msg("Core.Supports.Set", r#"["Char 1","Room 1"]"#)), "Room is new: resend");
        assert!(s.allows("Room.Info") && s.allows("room.wrongdir") && s.allows("Char.Vitals"));
        assert!(!s.allows("Comm.Channel"));
        assert!(!s.apply(&msg("Core.Supports.Add", r#"["Room 1"]"#)), "nothing new");
        s.apply(&msg("Core.Supports.Remove", r#"["Room"]"#));
        assert!(!s.allows("Room.Info"));
        s.apply(&msg("Core.Supports.Set", r#"["Room.Info 1"]"#));
        assert!(s.allows("Room.Info") && !s.allows("Room.WrongDir") && !s.allows("Char.Vitals"), "Set replaces");
        s.apply(&GmcpIn::Enabled(false));
        assert!(!s.allows("Room.Info") && !s.allows("Core.Goodbye"));
    }

    #[test]
    fn supports_before_agreement_take_effect_when_agreed() {
        let mut s = GmcpSupport::default();
        assert!(!s.apply(&msg("Core.Supports.Set", r#"["Room 1"]"#)), "not enabled yet");
        assert!(s.apply(&GmcpIn::Enabled(true)));
        assert!(s.allows("Room.Info"));
    }

    #[test]
    fn malformed_supports_are_ignored() {
        let mut s = GmcpSupport::default();
        s.apply(&GmcpIn::Enabled(true));
        assert!(!s.apply(&msg("Core.Supports.Set", "not json")));
        assert!(!s.apply(&msg("Core.Supports.Set", r#"{"Room":1}"#)));
        assert!(!s.allows("Room.Info"));
    }

    #[test]
    fn reads_window_size_from_naws() {
        let mut d = LineDecoder::new();
        let input = [IAC, WILL, NAWS, IAC, SB, NAWS, 0, 120, 0, 40, IAC, SE, b'h', b'i', b'\n'];
        assert_eq!(d.feed(&input), vec!["hi"]);
        assert_eq!(d.take_window_size(), Some((120, 40)));
        assert_eq!(d.take_window_size(), None, "reported once");
    }

    #[test]
    fn naws_size_with_an_escaped_255_byte() {
        let mut d = LineDecoder::new();
        d.feed(&[IAC, SB, NAWS, 1, IAC, IAC, 0, 50, IAC, SE]);
        assert_eq!(d.take_window_size(), Some((511, 50)));
    }

    #[test]
    fn naws_split_across_reads_and_resized() {
        let mut d = LineDecoder::new();
        d.feed(&[IAC, SB, NAWS, 0, 80]);
        assert_eq!(d.take_window_size(), None);
        d.feed(&[0, 24, IAC, SE]);
        assert_eq!(d.take_window_size(), Some((80, 24)));
        d.feed(&[IAC, SB, NAWS, 0, 100, 0, 30, IAC, SE]);
        assert_eq!(d.take_window_size(), Some((100, 30)));
    }

    #[test]
    fn malformed_or_other_subnegotiations_report_nothing() {
        let mut d = LineDecoder::new();
        d.feed(&[IAC, SB, NAWS, 0, 80, 0, IAC, SE]);
        d.feed(&[IAC, SB, 24, 0, 80, 0, 24, IAC, SE]);
        assert_eq!(d.take_window_size(), None);
        let mut long = vec![IAC, SB, NAWS];
        long.extend([7u8; 500]);
        long.extend([IAC, SE, b'o', b'k', b'\n']);
        assert_eq!(d.feed(&long), vec!["ok"]);
        assert_eq!(d.take_window_size(), None);
    }

    #[test]
    fn backspace_and_delete_erase_the_previous_character() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed(b"get knifee\x7f\n"), vec!["get knife"]);
        assert_eq!(d.feed(b"lookk\x08\n"), vec!["look"]);
    }

    #[test]
    fn erase_removes_a_whole_multibyte_character() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed("say café\x7f\x7fe\n".as_bytes()), vec!["say cae"]);
    }

    #[test]
    fn erase_on_empty_line_does_nothing() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed(b"\x7f\x08look\n"), vec!["look"]);
    }

    #[test]
    fn splits_lines_and_strips_cr() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed(b"look\r\nnorth\n"), vec!["look", "north"]);
    }

    #[test]
    fn keeps_partial_line_across_feeds() {
        let mut d = LineDecoder::new();
        assert!(d.feed(b"lo").is_empty());
        assert_eq!(d.feed(b"ok\n"), vec!["look"]);
    }

    #[test]
    fn strips_option_negotiation() {
        let mut d = LineDecoder::new();
        let input = [IAC, DO, 24, b'h', b'i', IAC, WILL, 31, b'\n'];
        assert_eq!(d.feed(&input), vec!["hi"]);
    }

    #[test]
    fn strips_subnegotiation() {
        let mut d = LineDecoder::new();
        let input = [IAC, SB, 24, 0, b'X', b'T', b'E', b'R', b'M', IAC, SE, b'o', b'k', b'\n'];
        assert_eq!(d.feed(&input), vec!["ok"]);
    }

    #[test]
    fn negotiation_split_across_feeds() {
        let mut d = LineDecoder::new();
        assert!(d.feed(&[b'a', IAC]).is_empty());
        assert!(d.feed(&[DO]).is_empty());
        assert_eq!(d.feed(&[1, b'b', b'\n']), vec!["ab"]);
    }

    #[test]
    fn strips_two_byte_commands() {
        let mut d = LineDecoder::new();
        // IAC NOP, IAC GA
        assert_eq!(d.feed(&[b'x', IAC, 241, IAC, 249, b'y', b'\n']), vec!["xy"]);
    }

    #[test]
    fn invalid_utf8_is_replaced_not_fatal() {
        let mut d = LineDecoder::new();
        let lines = d.feed(&[b's', b'a', b'y', b' ', 0xC3, 0x28, b'\n']);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("say "));
        assert!(lines[0].contains('\u{FFFD}'));
    }

    #[test]
    fn overlong_line_is_truncated() {
        let mut d = LineDecoder::new();
        let mut input = vec![b'a'; MAX_LINE * 3];
        assert!(d.feed(&input).is_empty());
        input.clear();
        input.extend_from_slice(b"bbb\nnext\n");
        let lines = d.feed(&input);
        assert_eq!(lines[0].len(), MAX_LINE);
        assert_eq!(lines[1], "next");
    }

    #[test]
    fn escaped_iac_is_dropped() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed(&[b'a', IAC, IAC, b'b', b'\n']), vec!["ab"]);
    }

    #[test]
    fn finish_returns_unterminated_line() {
        let mut d = LineDecoder::new();
        d.feed(b"look\nquit");
        assert_eq!(d.finish().as_deref(), Some("quit"));
        assert_eq!(d.finish(), None);
    }

    #[test]
    fn control_bytes_are_dropped_and_tab_becomes_space() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed(b"say\thi\x1b[31mred\x07\n"), vec!["say hi[31mred"]);
    }

    #[test]
    fn utf8_text_survives() {
        let mut d = LineDecoder::new();
        assert_eq!(d.feed("say héllo\n".as_bytes()), vec!["say héllo"]);
    }
}
