//! Splits long output into screen-sized pages.

use crate::color::colorize;

/// A 24-row terminal, less the --More-- row.
pub const DEFAULT_PAGE_LENGTH: u16 = 23;
pub const DEFAULT_PAGE_WIDTH:  u16 = 80;
pub const PAGE_LENGTH_RANGE: std::ops::RangeInclusive<u16> = 10..=200;
pub const PAGE_WIDTH_RANGE:  std::ops::RangeInclusive<u16> = 40..=250;
pub const MORE_PROMPT: &str = "{W}[ --More-- Enter: next page, q: stop ]{/} ";

/// A reported height the pager can use: 0 means the client does not know it.
pub fn usable_height(reported: Option<u16>) -> Option<u16> {
    reported.filter(|&h| h > 1)
}

pub fn usable_width(reported: Option<u16>) -> Option<u16> {
    reported.filter(|&w| w > 0)
}

/// Lines of output per page, or None when paging is off (a preference of 0).
/// A reported height loses one row to the --More-- line. Reports are held to
/// the same range players may choose, so a client that briefly reports a tiny
/// window does not page every line.
pub fn page_length(preferred: Option<u16>, reported: Option<u16>) -> Option<u16> {
    let (lo, hi) = (*PAGE_LENGTH_RANGE.start(), *PAGE_LENGTH_RANGE.end());
    match preferred {
        Some(0) => None,
        Some(n) => Some(n),
        None    => Some(usable_height(reported).map_or(DEFAULT_PAGE_LENGTH, |h| (h - 1).clamp(lo, hi))),
    }
}

pub fn page_width(preferred: Option<u16>, reported: Option<u16>) -> u16 {
    let (lo, hi) = (*PAGE_WIDTH_RANGE.start(), *PAGE_WIDTH_RANGE.end());
    preferred.unwrap_or_else(|| usable_width(reported).map_or(DEFAULT_PAGE_WIDTH, |w| w.clamp(lo, hi)))
}

/// Columns a character takes. CJK and emoji take two; a small table instead of
/// a crate, since paging only needs to be close.
fn char_width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// Screen rows one line takes once the client wraps it.
fn rows(line: &str, width: u16) -> usize {
    let mut cols = 0;
    for c in colorize(line.trim_end_matches('\n'), false).chars() {
        cols = if c == '\t' { (cols / 8 + 1) * 8 } else { cols + char_width(c) };
    }
    cols.div_ceil(width.max(1) as usize).max(1)
}

/// Returns the first page and, when the text does not fit, the rest.
/// Every page holds at least one line, however tall. A final unterminated line
/// (the command prompt) is never paged on its own: it takes the --More-- row.
pub fn split_page(text: &str, length: u16, width: u16) -> (String, Option<String>) {
    let mut used = 0;
    let mut end = 0;
    for line in text.split_inclusive('\n') {
        let r = rows(line, width);
        if used + r > length as usize && end > 0 {
            let rest = &text[end..];
            if !rest.contains('\n') {
                break;
            }
            return (text[..end].to_string(), Some(rest.to_string()));
        }
        used += r;
        end += line.len();
    }
    (text.to_string(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    #[test]
    fn preference_wins_over_the_client_report() {
        assert_eq!(page_length(Some(30), Some(50)), Some(30));
        assert_eq!(page_width(Some(100), Some(132)), 100);
    }

    #[test]
    fn reported_height_leaves_a_row_for_the_more_line() {
        assert_eq!(page_length(None, Some(41)), Some(40));
    }

    #[test]
    fn unknown_size_uses_defaults() {
        assert_eq!(page_length(None, None), Some(DEFAULT_PAGE_LENGTH));
        assert_eq!(page_length(None, Some(0)), Some(DEFAULT_PAGE_LENGTH));
        assert_eq!(page_width(None, Some(0)), DEFAULT_PAGE_WIDTH);
        assert_eq!(page_width(None, None), DEFAULT_PAGE_WIDTH);
    }

    #[test]
    fn zero_preference_turns_paging_off() {
        assert_eq!(page_length(Some(0), Some(40)), None);
    }

    #[test]
    fn short_text_is_one_page() {
        let text = lines(5);
        assert_eq!(split_page(&text, 10, 80), (text.clone(), None));
    }

    #[test]
    fn long_text_splits_at_the_page_length() {
        let (first, rest) = split_page(&lines(25), 10, 80);
        assert_eq!(first, lines(10));
        assert!(rest.unwrap().starts_with("line 11\n"));
    }

    #[test]
    fn wrapped_lines_count_as_several_rows() {
        let text = format!("{}\nshort\nnext\n", "x".repeat(100));
        let (first, rest) = split_page(&text, 3, 40);
        assert_eq!(first, format!("{}\n", "x".repeat(100)), "100 chars at width 40 fill 3 rows");
        assert_eq!(rest.as_deref(), Some("short\nnext\n"));
    }

    #[test]
    fn wide_characters_and_tabs_count_their_columns() {
        assert_eq!(rows(&"漢".repeat(30), 40), 2, "30 wide characters are 60 columns");
        assert_eq!(rows(&"\t".repeat(6), 40), 2, "6 tabs reach column 48");
        assert_eq!(rows("plain", 40), 1);
    }

    #[test]
    fn color_codes_take_no_width() {
        let text = format!("{{Y}}{}{{/}}\nnext\n", "x".repeat(40));
        let (first, _) = split_page(&text, 2, 40);
        assert_eq!(first, text, "one row each");
    }

    #[test]
    fn a_line_taller_than_the_page_still_gets_shown() {
        let text = format!("{}\nafter\n", "x".repeat(500));
        let (first, rest) = split_page(&text, 3, 40);
        assert!(first.starts_with("xxx"));
        assert_eq!(rest.as_deref(), Some("after\n"));
    }

    #[test]
    fn prompt_alone_is_not_paged() {
        let text = format!("{}{{c}}>{{/}} ", lines(3));
        assert_eq!(split_page(&text, 3, 80), (text.clone(), None));
    }

    #[test]
    fn prompt_stays_with_the_last_page() {
        let text = format!("{}{{c}}>{{/}} ", lines(5));
        let (first, rest) = split_page(&text, 3, 80);
        assert_eq!(first, lines(3));
        assert_eq!(rest.as_deref(), Some("line 4\nline 5\n{c}>{/} "));
    }

    #[test]
    fn tiny_or_huge_reports_are_held_to_the_allowed_range() {
        assert_eq!(page_length(None, Some(3)), Some(10));
        assert_eq!(page_length(None, Some(1000)), Some(200));
        assert_eq!(page_width(None, Some(1)), 40);
        assert_eq!(page_width(None, Some(1000)), 250);
        assert_eq!(page_length(None, Some(1)), Some(DEFAULT_PAGE_LENGTH), "1 row is not a usable report");
    }
}
