//! Safe repair for word-gluing artifacts in extracted text.
//!
//! Layout extraction sometimes drops the space between a German/English
//! function word and the following capitalized word (`DerKoreakrieg`,
//! `DieHugenotten`, `TheUnitedStates`). Splitting only this narrow pattern
//! fixes headings and search tokens without touching ordinary compounds,
//! camel-case brand names, URLs or file paths.

const FUNCTION_WORDS: &[&str] = &[
    // German (longest variants first where one is a prefix of another).
    "Während", "Einen", "Einem", "Einer", "Über", "Unter", "Wenn", "Weil", "Aber", "Oder", "Und",
    "Für", "Der", "Die", "Das", "Den", "Dem", "Des", "Eine", "Ein", "Am", "An", "Auf", "Aus",
    "Bei", "Beim", "Im", "In", "Mit", "Nach", "Von", "Vom", "Zu", "Zum", "Zur", "Vor",
    // English.
    "Because", "Their", "These", "Those", "Which", "While", "Where", "About", "Should", "Would",
    "Could", "From", "Into", "When", "With", "This", "That", "They", "Your", "Have", "Were",
    "Will", "What", "And", "But", "For", "Not", "Our", "The", "You", "Are", "Was", "Can", "Her",
    "His", "Its",
];

/// Exact tokens that look like a function-word prefix but are single brand or
/// product names and must stay intact.
const BRAND_ALLOWLIST: &[&str] = &[
    "InDesign", "InCopy", "InVision", "InShot", "InBev", "YouTube", "YouTrack", "Youku",
];

fn is_separator_boundary(previous: Option<char>) -> bool {
    match previous {
        None => true,
        Some(ch) if ch.is_alphanumeric() => false,
        Some('/' | '.' | '_' | '@' | '=' | '&' | '?' | '#' | '-') => false,
        Some(_) => true,
    }
}

/// Split `DerKoreakrieg` → `Der Koreakrieg`, `DieFDJ` → `Die FDJ` and
/// `OderNeiße` → `Oder-Neiße`, while preserving punctuation, URLs, file
/// paths and allowlisted camel-case brand names.
pub fn normalize_fused_function_words(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        if !chars[index].is_alphanumeric() {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && chars[index].is_alphanumeric() {
            index += 1;
        }
        let word: String = chars[start..index].iter().collect();
        let previous = start.checked_sub(1).map(|pos| chars[pos]);
        if !is_separator_boundary(previous) || BRAND_ALLOWLIST.contains(&word.as_str()) {
            out.push_str(&word);
            continue;
        }
        let mut split = None;
        for prefix in FUNCTION_WORDS {
            let Some(rest) = word.strip_prefix(prefix) else {
                continue;
            };
            if rest.chars().next().is_some_and(char::is_uppercase)
                && rest.chars().count() >= 3
                && !BRAND_ALLOWLIST.contains(&word.as_str())
            {
                split = Some((*prefix, rest));
                break;
            }
        }
        match split {
            Some((prefix, rest)) => {
                out.push_str(prefix);
                out.push(if word == "OderNeiße" { '-' } else { ' ' });
                out.push_str(rest);
            }
            None => out.push_str(&word),
        }
    }
    out
}

fn is_hyphen_word_char(ch: char) -> bool {
    ch.is_alphabetic() || ch.is_ascii_digit()
}

/// Collect lowercase unhyphenated tokens and mid-line hyphenated tokens from
/// clean text. Used as the conservative lookup context for rescue line-wrap
/// de-hyphenation.
pub fn collect_hyphenation_vocabulary(
    text: &str,
) -> (
    std::collections::HashSet<String>,
    std::collections::HashSet<String>,
) {
    let mut vocab = std::collections::HashSet::new();
    let mut hyphenated = std::collections::HashSet::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if !is_hyphen_word_char(chars[index]) {
            index += 1;
            continue;
        }
        let mut token = String::new();
        while index < chars.len() {
            if is_hyphen_word_char(chars[index]) {
                token.push(chars[index]);
                index += 1;
            } else if chars[index] == '-'
                && !token.is_empty()
                && index + 1 < chars.len()
                && is_hyphen_word_char(chars[index + 1])
            {
                token.push('-');
                index += 1;
            } else {
                break;
            }
        }
        if token.contains('-') {
            let lower = token.to_lowercase();
            hyphenated.insert(lower.clone());
            let parts: Vec<&str> = lower.split('-').collect();
            for end in 2..=parts.len() {
                hyphenated.insert(parts[..end].join("-"));
            }
        } else if !token.is_empty() {
            vocab.insert(token.to_lowercase());
        }
    }
    (vocab, hyphenated)
}

/// Conservative German/English line-wrap de-hyphenation for rescued text.
///
/// Soft hyphens are removed unconditionally. A hyphen before a line break is
/// kept (only the break is removed) for uppercase right-hand words, all-caps
/// or numeric left parts, coordination conjunctions (`Vor- und Nachteile`),
/// and mid-line hyphenated compounds from the book. Lowercase wrapped words
/// are joined only when the joined form is in the clean book vocabulary, or
/// the left part is an absent stem and not a common hyphenating prefix.
/// Ambiguous cases retain the hyphen.
pub fn dehyphenate_linebreaks(
    text: &str,
    vocab: &std::collections::HashSet<String>,
    hyphenated: &std::collections::HashSet<String>,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\u{00ad}' {
            index += 1;
            // A soft hyphen at a line wrap joins the word without a break.
            let mut probe = index;
            while probe < chars.len() && matches!(chars[probe], ' ' | '\t') {
                probe += 1;
            }
            if probe < chars.len() && matches!(chars[probe], '\n' | '\r') {
                if chars[probe] == '\r' && probe + 1 < chars.len() && chars[probe + 1] == '\n' {
                    probe += 2;
                } else {
                    probe += 1;
                }
                while probe < chars.len() && matches!(chars[probe], ' ' | '\t') {
                    probe += 1;
                }
                index = probe;
            }
            continue;
        }
        if chars[index] == '-' && out.chars().last().is_some_and(is_hyphen_word_char) {
            let mut probe = index + 1;
            while probe < chars.len() && matches!(chars[probe], ' ' | '\t') {
                probe += 1;
            }
            if probe < chars.len() && matches!(chars[probe], '\n' | '\r') {
                if chars[probe] == '\r' && probe + 1 < chars.len() && chars[probe + 1] == '\n' {
                    probe += 2;
                } else {
                    probe += 1;
                }
                while probe < chars.len() && matches!(chars[probe], ' ' | '\t') {
                    probe += 1;
                }
                if probe < chars.len() && is_hyphen_word_char(chars[probe]) {
                    let right_start = probe;
                    let mut right_end = probe;
                    while right_end < chars.len() && is_hyphen_word_char(chars[right_end]) {
                        right_end += 1;
                    }
                    let right: String = chars[right_start..right_end].iter().collect();
                    let left_start = out
                        .char_indices()
                        .rev()
                        .take_while(|(_, ch)| is_hyphen_word_char(*ch) || *ch == '-')
                        .last()
                        .map(|(offset, _)| offset)
                        .unwrap_or(out.len());
                    let left = out[left_start..].to_string();
                    let right_lower = right.to_lowercase();
                    let left_lower = left.to_lowercase();
                    let conjunction = matches!(
                        right_lower.as_str(),
                        "und" | "oder" | "bzw" | "sowie" | "and" | "or"
                    );
                    let keep_hyphen = conjunction
                        || right.chars().next().is_some_and(char::is_uppercase)
                        || left.chars().count() <= 1
                        || left
                            .chars()
                            .all(|ch| ch.is_uppercase() || ch.is_ascii_digit())
                        || hyphenated.contains(&format!("{left_lower}-{right_lower}"));
                    let joined = format!("{left_lower}{right_lower}");
                    let common_prefix = matches!(
                        left_lower.as_str(),
                        "self" | "non" | "anti" | "well" | "co" | "ex" | "sub" | "pre" | "post"
                    );
                    let join_without_hyphen = !keep_hyphen
                        && left.chars().last().is_some_and(char::is_lowercase)
                        && right.chars().next().is_some_and(char::is_lowercase)
                        && (vocab.contains(&joined)
                            || (!vocab.contains(&left_lower) && !common_prefix));
                    if keep_hyphen {
                        out.push('-');
                        if conjunction {
                            out.push(' ');
                        }
                    } else if !join_without_hyphen {
                        out.push('-');
                    }
                    index = right_start;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// Normalize extracted block text in place (currently fused function-word
/// gluing). Applied after corrections/rescues so correction hashes keep
/// matching the raw extracted blocks stored in `blocks.jsonl`.
pub fn normalize_pages(pages: &mut [crate::chunk::PageDoc]) {
    for page in pages {
        for block in &mut page.blocks {
            let normalized = normalize_fused_function_words(&block.text);
            if normalized != block.text {
                block.text = normalized;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_real_german_glued_headings() {
        assert_eq!(
            normalize_fused_function_words("DerKoreakrieg"),
            "Der Koreakrieg"
        );
        assert_eq!(
            normalize_fused_function_words("DieHugenotten"),
            "Die Hugenotten"
        );
        assert_eq!(normalize_fused_function_words("DieFDJ"), "Die FDJ");
        assert_eq!(
            normalize_fused_function_words("DerKampf gegen den Terrorismus"),
            "Der Kampf gegen den Terrorismus"
        );
        assert_eq!(
            normalize_fused_function_words("östlich der OderNeiße-Linie"),
            "östlich der Oder-Neiße-Linie"
        );
    }

    #[test]
    fn leaves_ordinary_words_brands_and_urls_alone() {
        for text in [
            "InDesign und PowerPoint",
            "YouTube-Videos",
            "https://example.com/InDesign",
            "DDR-Bürgern und osteuropäische Geschichte",
            "Derby in der Schule",
            "Android und Windows",
        ] {
            assert_eq!(normalize_fused_function_words(text), text, "{text}");
        }
    }

    #[test]
    fn dehyphenation_joins_wrapped_words_with_book_vocabulary() {
        let (vocab, hyphenated) = collect_hyphenation_vocabulary(
            "Die Entwicklung der Wiedervereinigung und die Regierung. \
             Die sugar-free Diät, der Ost-West-Konflikt und die Nord-Süd-Konferenz. \
             Vor- und Nachteile; government.",
        );
        assert!(vocab.contains("entwicklung"));
        assert!(hyphenated.contains("ost-west"));
        assert!(hyphenated.contains("nord-süd-konferenz"));

        assert_eq!(
            dehyphenate_linebreaks(
                "Die Entwick-\nlung und die Wieder-\nvereinigung.",
                &vocab,
                &hyphenated
            ),
            "Die Entwicklung und die Wiedervereinigung."
        );
        assert_eq!(
            dehyphenate_linebreaks("Die sugar-\nfree Diät", &vocab, &hyphenated),
            "Die sugar-free Diät"
        );
        assert_eq!(
            dehyphenate_linebreaks("govern-\nment policy", &vocab, &hyphenated),
            "government policy"
        );
        assert_eq!(
            dehyphenate_linebreaks("Wieder\u{00ad}\nvereinigung", &vocab, &hyphenated),
            "Wiedervereinigung"
        );
    }

    #[test]
    fn dehyphenation_keeps_true_hyphens_caps_numeric_and_coordinations() {
        let (vocab, hyphenated) = collect_hyphenation_vocabulary(
            "Die sugar-free Diät, der Ost-West-Konflikt und die Nord-Süd-Konferenz. \
             DDR-Regierung; 1945-1990; self-directed.",
        );
        for (input, expected) in [
            (
                "Der Ost-West-\nKonflikt bleibt.",
                "Der Ost-West-Konflikt bleibt.",
            ),
            (
                "Die Nord-Süd-\nkonferenz tagt.",
                "Die Nord-Süd-konferenz tagt.",
            ),
            ("Vor-\nund Nachteile", "Vor- und Nachteile"),
            ("Die DDR-\nRegierung", "Die DDR-Regierung"),
            ("Von 1945-\n1990", "Von 1945-1990"),
            ("self-\ndirected learning", "self-directed learning"),
            ("Die Entwick-\nLung", "Die Entwick-Lung"),
        ] {
            assert_eq!(
                dehyphenate_linebreaks(input, &vocab, &hyphenated),
                expected,
                "{input}"
            );
        }
    }

    #[test]
    fn preserves_punctuation_around_split_tokens() {
        assert_eq!(
            normalize_fused_function_words("(DieHugenotten), DerKampf!"),
            "(Die Hugenotten), Der Kampf!"
        );
    }
}
