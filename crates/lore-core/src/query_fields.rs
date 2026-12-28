//! Lightweight fielded query syntax for CLI/MCP search.
//!
//! Examples:
//! - `Mauerbau kind:exercise`
//! - `Inhaltsverzeichnis role:contents`
//! - `Dolchstoßlegende page:216-217`
//! - `kind:vocabulary book:...` (filter-only query; callers may browse)

use crate::db::SearchHit;
use crate::error::{CoreError, Result};
use crate::structure::SectionRole;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryFields {
    /// Query text with recognised field tokens removed.
    pub text: String,
    pub kind: Option<String>,
    pub role: Option<SectionRole>,
    pub page: Option<(u32, u32)>,
}

impl QueryFields {
    pub fn has_filters(&self) -> bool {
        self.kind.is_some() || self.role.is_some() || self.page.is_some()
    }

    pub fn has_any(&self) -> bool {
        self.has_filters() || !self.text.is_empty()
    }
}

fn parse_page_range(value: &str) -> Option<(u32, u32)> {
    let value = value.trim();
    let mut parts = value.split('-');
    let start = parts.next()?.trim().parse::<u32>().ok()?;
    let end = parts
        .next()
        .map(|part| part.trim().parse::<u32>().ok())
        .unwrap_or(Some(start))?;
    if parts.next().is_some() || start == 0 || end == 0 {
        return None;
    }
    Some((start.min(end), start.max(end)))
}

fn parse_role(value: &str) -> Result<SectionRole> {
    let role = value.trim().to_lowercase();
    let parsed = match role.as_str() {
        "main" | "content" => SectionRole::Main,
        "front_matter" | "front-matter" | "frontmatter" => SectionRole::FrontMatter,
        "contents" | "toc" => SectionRole::Contents,
        "vocabulary" | "vocab" => SectionRole::Vocabulary,
        "solutions" | "solution" => SectionRole::Solutions,
        "appendix" => SectionRole::Appendix,
        "skills" => SectionRole::Skills,
        _ => {
            return Err(CoreError::msg(format!(
                "unknown role '{value}' (use main, front_matter, contents, vocabulary, solutions, appendix or skills)"
            )));
        }
    };
    Ok(parsed)
}

/// Remove recognised `field:value` tokens from a query. Unrecognised tokens
/// (for example `Text:`, URLs or clock times) remain part of the query text.
pub fn parse_query_fields(input: &str) -> Result<QueryFields> {
    let mut fields = QueryFields::default();
    let mut remaining = Vec::new();
    for token in input.split_whitespace() {
        let (key, value) = match token.split_once(':') {
            Some((key, value)) if !value.is_empty() => (key.to_lowercase(), value),
            _ => {
                remaining.push(token);
                continue;
            }
        };
        match key.as_str() {
            "kind" => {
                let kind = value.trim().to_lowercase();
                if kind.is_empty()
                    || !kind
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
                {
                    return Err(CoreError::msg(format!("invalid kind '{value}'")));
                }
                fields.kind = Some(kind);
            }
            "role" => fields.role = Some(parse_role(value)?),
            "page" | "seite" => {
                let range = parse_page_range(value).ok_or_else(|| {
                    CoreError::msg(format!("invalid page '{value}' (use 58 or 58-59)"))
                })?;
                fields.page = Some(range);
            }
            _ => remaining.push(token),
        }
    }
    fields.text = remaining.join(" ");
    Ok(fields)
}

/// Whether a search hit satisfies the recognised field constraints.
pub fn hit_matches_query_fields(hit: &SearchHit, fields: &QueryFields) -> bool {
    if let Some(kind) = &fields.kind
        && !hit.kind.eq_ignore_ascii_case(kind)
    {
        return false;
    }
    if let Some(role) = fields.role
        && hit.role != role
    {
        return false;
    }
    if let Some((start, end)) = fields.page {
        let (hit_start, hit_end) = page_span(&hit.pages).unwrap_or((0, 0));
        if hit_start == 0 || hit_start > end || start > hit_end {
            return false;
        }
    }
    true
}

fn page_span(pages: &str) -> Option<(u32, u32)> {
    let trimmed = pages.trim();
    if let Some((a, b)) = trimmed.split_once(['-', '–', '—']) {
        let start = a.trim().parse::<u32>().ok()?;
        let end = b.trim().parse::<u32>().ok()?;
        Some((start.min(end), start.max(end)))
    } else {
        let page = trimmed.parse::<u32>().ok()?;
        Some((page, page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_fields_and_keeps_other_colons() {
        let parsed = parse_query_fields("Mauerbau kind:exercise page:58-59 Text: Quelle").unwrap();
        assert_eq!(parsed.text, "Mauerbau Text: Quelle");
        assert_eq!(parsed.kind.as_deref(), Some("exercise"));
        assert_eq!(parsed.page, Some((58, 59)));
        assert_eq!(parsed.role, None);
        assert!(parsed.has_filters());
        assert!(parsed.has_any());

        let role = parse_query_fields("Inhaltsverzeichnis role:contents").unwrap();
        assert_eq!(role.text, "Inhaltsverzeichnis");
        assert_eq!(role.role, Some(SectionRole::Contents));
    }

    #[test]
    fn rejects_invalid_field_values_but_allows_filter_only_queries() {
        assert!(parse_query_fields("x page:abc").is_err());
        assert!(parse_query_fields("x role:unknown").is_err());
        let only = parse_query_fields("kind:solution").unwrap();
        assert_eq!(only.text, "");
        assert!(only.has_any());
        assert!(!parse_query_fields("   ").unwrap().has_any());
    }
}
