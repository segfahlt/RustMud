//! How a player's words pick out a thing. A thing answers to its keywords and
//! to any part of the name players see: "l dog" and "l eared" both find "a
//! dog-eared paperback", and "l hand scanner" finds "a quality hand scanner".

/// Whether `input` names a thing with these `keywords` and this visible name.
/// A keyword matches when it starts with `input`. Otherwise every word typed
/// must start a word of the visible name, in order. Hyphenated words also
/// answer to their parts, and a leading article never counts, so "a" alone
/// matches nothing.
pub fn name_matches(input: &str, keywords: &[String], visible: &str) -> bool {
    keyword_matches(input, keywords) || words_match(input, visible)
}

/// What the player typed, lowercased, without a leading article: "the note"
/// looks for "note". An article on its own is kept, and matches nothing.
fn typed(input: &str) -> String {
    let input = input.trim().to_lowercase();
    for article in ["a ", "an ", "the ", "some "] {
        if let Some(rest) = input.strip_prefix(article) {
            let rest = rest.trim_start();
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    input
}

pub fn keyword_matches(input: &str, keywords: &[String]) -> bool {
    let input = typed(input);
    !input.is_empty() && keywords.iter().any(|k| k.to_lowercase().starts_with(&input))
}

pub fn words_match(input: &str, visible: &str) -> bool {
    let input = typed(input);
    if input.is_empty() {
        return false;
    }
    let words = name_words(visible);
    let mut at = 0;
    for typed in input.split_whitespace() {
        match words[at..].iter().position(|w| w.starts_with(typed)) {
            Some(i) => at += i + 1,
            None    => return false,
        }
    }
    true
}

fn name_words(visible: &str) -> Vec<String> {
    let plain = crate::color::colorize(visible, false).to_lowercase();
    let mut words = Vec::new();
    for (i, raw) in plain.split_whitespace().enumerate() {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
        if word.is_empty() || (i == 0 && matches!(word, "a" | "an" | "the" | "some")) {
            continue;
        }
        words.push(word.to_string());
        if word.contains('-') {
            words.extend(word.split('-').filter(|p| !p.is_empty()).map(str::to_string));
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kw(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn any_part_of_the_visible_name_matches() {
        let k = kw(&["book", "paperback"]);
        for input in ["dog-eared", "dog", "eared", "dog-e", "paper", "dog paperback", "DOG-EARED PAPERBACK"] {
            assert!(name_matches(input, &k, "a dog-eared paperback"), "{input}");
        }
        assert!(name_matches("bo", &k, "a dog-eared paperback"), "keywords still work");
    }

    #[test]
    fn several_words_match_in_order() {
        let none = kw(&[]);
        assert!(name_matches("quality hand", &none, "a quality hand scanner"));
        assert!(name_matches("hand scanner", &none, "a quality hand scanner"));
        assert!(name_matches("qual scan", &none, "a quality hand scanner"));
        assert!(!name_matches("scanner hand", &none, "a quality hand scanner"), "order matters");
        assert!(!name_matches("hand hand", &none, "a quality hand scanner"), "each word once");
    }

    #[test]
    fn articles_punctuation_and_colour_are_ignored() {
        let none = kw(&[]);
        assert!(!name_matches("a", &none, "a quality hand scanner"));
        assert!(!name_matches("", &none, "a quality hand scanner"));
        assert!(name_matches("dune", &none, "a paper copy of 'Dune'"));
        assert!(name_matches("copy of", &none, "a paper copy of 'Dune'"));
        assert!(name_matches("rifle", &none, "{R}a battered rifle{/}"));
        assert!(!name_matches("knife", &none, "a quality hand scanner"));
        assert!(name_matches("the scanner", &none, "a quality hand scanner"), "an article typed is skipped");
        assert!(name_matches("a note", &kw(&["note"]), "a handwritten note"));
        assert!(!name_matches("the", &none, "the quality hand scanner"));
    }
}
