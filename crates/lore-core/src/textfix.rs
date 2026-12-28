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
    fn preserves_punctuation_around_split_tokens() {
        assert_eq!(
            normalize_fused_function_words("(DieHugenotten), DerKampf!"),
            "(Die Hugenotten), Der Kampf!"
        );
    }
}
