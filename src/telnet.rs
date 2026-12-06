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
/// A subnegotiation longer than this is not one we read; its bytes are dropped.
const MAX_SUB: usize = 64;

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
    line:   Vec<u8>,
    sub:    Vec<u8>,
    window: Option<(u16, u16)>,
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
                        WILL | WONT | DO | DONT => State::Option,
                        SB  => { self.sub.clear(); State::Sub }
                        _   => State::Data,
                    };
                }
                State::Option => self.state = State::Data,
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

    fn push_sub(&mut self, b: u8) {
        if self.sub.len() < MAX_SUB {
            self.sub.push(b);
        }
    }

    fn end_sub(&mut self) {
        if let [NAWS, w1, w2, h1, h2] = self.sub[..] {
            self.window = Some((u16::from_be_bytes([w1, w2]), u16::from_be_bytes([h1, h2])));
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

#[cfg(test)]
mod tests {
    use super::*;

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
