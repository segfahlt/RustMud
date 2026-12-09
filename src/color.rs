/// Expands `{tag}` color codes in `text` to ANSI escape sequences.
/// When `color` is false, known tags are stripped and unknown tags pass through.
///
/// Tags:
///   Normal:  {k} {r} {g} {y} {b} {m} {c} {w}   (black red green yellow blue magenta cyan white)
///   Bright:  {K} {R} {G} {Y} {B} {M} {C} {W}
///   Style:   {*} bold   {/} reset all
///
/// Unknown tags (e.g. {foo}) are emitted literally so prose braces don't get eaten.
/// `{{` is a literal `{`, which is how `escape_player_text` neutralises tags.
///
/// TODO: derive `color` per-client from TTYPE/MTTS telnet negotiation.
pub fn colorize(text: &str, color: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open + 1..];
        if let Some(after) = rest.strip_prefix('{') {
            out.push('{');
            rest = after;
            continue;
        }
        match rest.find('}') {
            Some(close) => {
                let tag = &rest[..close];
                rest = &rest[close + 1..];
                match expand_tag(tag, color) {
                    Some(code) => out.push_str(code),
                    None => { out.push('{'); out.push_str(tag); out.push('}'); }
                }
            }
            None => {
                // No closing brace — emit the '{' and leave the rest unchanged.
                out.push('{');
            }
        }
    }
    out.push_str(rest);
    out
}

/// Makes player-written text safe to embed in output that goes through
/// `colorize`: color tags are escaped so they show literally, and control
/// characters (including ESC, which starts raw ANSI sequences) are removed,
/// as are invisible characters that reorder, hide or break other text.
pub fn escape_player_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '{' => out.push_str("{{"),
            c if c.is_control() || invisible(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// Characters that reorder, hide or break other text: right-to-left marks
/// and overrides could reverse what others wrote on the same line, zero-width
/// spaces, fillers and tag characters hide text, and separators fake a new
/// line. The zero-width joiners (U+200C, U+200D) stay: emoji sequences and
/// Persian and Indic scripts need them.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}'
        | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{3164}'
        | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

fn expand_tag(tag: &str, color: bool) -> Option<&'static str> {
    if !color {
        return match tag {
            "k"|"r"|"g"|"y"|"b"|"m"|"c"|"w"|
            "K"|"R"|"G"|"Y"|"B"|"M"|"C"|"W"|
            "*"|"/" => Some(""),
            _ => None,
        };
    }
    Some(match tag {
        // Normal (dim) foreground colors
        "k" => "\x1b[30m",
        "r" => "\x1b[31m",
        "g" => "\x1b[32m",
        "y" => "\x1b[33m",
        "b" => "\x1b[34m",
        "m" => "\x1b[35m",
        "c" => "\x1b[36m",
        "w" => "\x1b[37m",
        // Bright foreground colors
        "K" => "\x1b[90m",
        "R" => "\x1b[91m",
        "G" => "\x1b[92m",
        "Y" => "\x1b[93m",
        "B" => "\x1b[94m",
        "M" => "\x1b[95m",
        "C" => "\x1b[96m",
        "W" => "\x1b[97m",
        // Style
        "*" => "\x1b[1m",
        "/" => "\x1b[0m",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invisible_and_reordering_characters_are_removed() {
        assert_eq!(escape_player_text("hi\u{202E}dlrow\u{200B} there\u{2028}fake"), "hidlrow therefake");
        assert_eq!(escape_player_text("café, naïve, 日本"), "café, naïve, 日本", "ordinary text is untouched");
        assert_eq!(escape_player_text("a\u{E0068}\u{E0069}b\u{3164}c"), "abc", "tag characters and fillers");
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(escape_player_text(family), family, "joiners stay for emoji");
        assert_eq!(escape_player_text("\u{0645}\u{06CC}\u{200C}\u{062E}"), "\u{0645}\u{06CC}\u{200C}\u{062E}", "and for Persian");
    }

    #[test] fn no_tags_unchanged()     { assert_eq!(colorize("hello", true),  "hello"); }
    #[test] fn no_tags_no_color()      { assert_eq!(colorize("hello", false), "hello"); }

    #[test]
    fn known_tag_expands() {
        assert_eq!(colorize("{r}red{/}", true), "\x1b[31mred\x1b[0m");
    }

    #[test]
    fn known_tag_stripped_when_no_color() {
        assert_eq!(colorize("{r}red{/}", false), "red");
    }

    #[test]
    fn unknown_tag_passes_through() {
        assert_eq!(colorize("{foo} bar", true),  "{foo} bar");
        assert_eq!(colorize("{foo} bar", false), "{foo} bar");
    }

    #[test]
    fn unclosed_brace_passes_through() {
        assert_eq!(colorize("cost {gold", true), "cost {gold");
    }

    #[test]
    fn bright_colors_expand() {
        assert_eq!(colorize("{R}", true), "\x1b[91m");
        assert_eq!(colorize("{W}", true), "\x1b[97m");
    }

    #[test]
    fn bold_and_reset() {
        assert_eq!(colorize("{*}bold{/}", true), "\x1b[1mbold\x1b[0m");
    }

    #[test]
    fn multiple_tags() {
        let result = colorize("{g}Go {r}stop{/}", true);
        assert_eq!(result, "\x1b[32mGo \x1b[31mstop\x1b[0m");
    }

    #[test]
    fn double_brace_is_literal() {
        assert_eq!(colorize("a {{ b", true), "a { b");
        assert_eq!(colorize("{{r}red", true), "{r}red");
        assert_eq!(colorize("{{r}red", false), "{r}red");
    }

    #[test]
    fn escaped_player_text_shows_tags_literally() {
        let shown = colorize(&format!("{{y}}{}{{/}}", escape_player_text("hi {r}red{/} {k}")), true);
        assert_eq!(shown, "\x1b[33mhi {r}red{/} {k}\x1b[0m");
    }

    #[test]
    fn escape_strips_control_characters() {
        assert_eq!(escape_player_text("a\x1b[5mb\x07c\u{9b}d"), "a[5mbcd");
    }

    #[test]
    fn escape_keeps_ordinary_text() {
        assert_eq!(escape_player_text("Hello, Bob! héllo"), "Hello, Bob! héllo");
    }

    #[test]
    fn tag_adjacent_to_text() {
        assert_eq!(colorize("a{r}b{/}c", true), "a\x1b[31mb\x1b[0mc");
    }
}
