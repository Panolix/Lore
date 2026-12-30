//! Vision-model text rescue for pages whose OCR failed or found almost nothing.
//!
//! Rescue output is deliberately separate from the source extraction: it never
//! overwrites `blocks.jsonl` or the page image. Chunking reads `rescue.json`
//! only for candidate pages, and the records keep the model name and a
//! generated flag so agents can distinguish source OCR from an AI transcription.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::chunk::{Block, PageDoc};
use crate::error::Result;
use crate::fsutil::write_json_atomic;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RescuePage {
    pub page: u32,
    pub text: String,
    pub model: String,
    #[serde(default)]
    pub ai_generated: bool,
    #[serde(default)]
    pub reviewed: bool,
    pub created_at: String,
    /// Fingerprint of the page's extraction quality when this rescue was
    /// written. A later re-extraction with different OCR stats invalidates the
    /// old rescue instead of masking improved text. None = legacy record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_signature: Option<String>,
}

fn label_signature(label: &serde_json::Value) -> String {
    let confidence = label
        .get("ocr_confidence")
        .and_then(serde_json::Value::as_f64)
        .map(|value| (value * 10.0).round() / 10.0);
    let round_opt = |key: &str| {
        label
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .map(|value| (value * 100.0).round() / 100.0)
    };
    let canonical = serde_json::json!({
        "chars": label.get("chars").and_then(serde_json::Value::as_u64).unwrap_or(0),
        "needs_ocr": label.get("needs_ocr").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "ocr": label.get("ocr").and_then(serde_json::Value::as_bool).unwrap_or(false),
        "has_text_layer": label.get("has_text_layer").and_then(serde_json::Value::as_bool),
        "ocr_confidence": confidence,
        "ocr_confidence_mean": round_opt("ocr_confidence_mean"),
        "ocr_confidence_p10": round_opt("ocr_confidence_p10"),
        "ocr_low_conf_char_ratio": round_opt("ocr_low_conf_char_ratio"),
        "formula_loss": label.get("formula_loss").and_then(serde_json::Value::as_bool).unwrap_or(false),
    });
    crate::chunk::content_hash(&canonical.to_string())
}

/// Parse every page label's freshness signature once per book operation.
/// Both indexing (`apply_rescued_pages`) and rescue generation use this so a
/// stale rescue is neither indexed nor allowed to block its replacement.
pub fn page_signatures(book_dir: &Path) -> HashMap<u32, String> {
    let Ok(text) = std::fs::read_to_string(book_dir.join("meta.json")) else {
        return HashMap::new();
    };
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(crate::fsutil::strip_bom(&text))
    else {
        return HashMap::new();
    };
    let Some(labels) = meta
        .get("page_labels")
        .and_then(serde_json::Value::as_array)
    else {
        return HashMap::new();
    };
    labels
        .iter()
        .filter_map(|label| {
            let page = label.get("page").and_then(serde_json::Value::as_u64)? as u32;
            Some((page, label_signature(label)))
        })
        .collect()
}

/// Hash of the extraction-quality fields for one page in `meta.json`.
pub fn page_signature(book_dir: &Path, page: u32) -> Option<String> {
    page_signatures(book_dir).get(&page).cloned()
}

/// Shared freshness predicate: a signed rescue is current only while the page's
/// extraction-quality fields still hash to its signature. Legacy unsigned
/// records remain valid (documented historical behavior).
pub fn rescue_is_current(rescue: &RescuePage, signatures: &HashMap<u32, String>) -> bool {
    match &rescue.page_signature {
        Some(expected) => {
            signatures.get(&rescue.page).map(String::as_str) == Some(expected.as_str())
        }
        None => true,
    }
}

/// Read normalized glare ROI boxes (`[x0, y0, x1, y1]`) exported by
/// Textbook Scanner in `scanner-sidecar.json` for targeted patch rescue.
pub fn read_scanner_glare_bboxes(book_dir: &Path) -> HashMap<u32, [f64; 4]> {
    let mut out = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(book_dir.join("scanner-sidecar.json")) else {
        return out;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(crate::fsutil::strip_bom(&raw)) else {
        return out;
    };
    let Some(pages) = json.get("pages").and_then(serde_json::Value::as_array) else {
        return out;
    };
    for entry in pages {
        let Some(page) = entry.get("pdf_page").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let Some(arr) = entry
            .get("glare_bbox_norm")
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        if arr.len() != 4 {
            continue;
        }
        let coords: Vec<f64> = arr.iter().filter_map(serde_json::Value::as_f64).collect();
        if coords.len() == 4
            && coords.iter().all(|v| v.is_finite())
            && 0.0 <= coords[0]
            && coords[0] < coords[2]
            && coords[2] <= 1.0
            && 0.0 <= coords[1]
            && coords[1] < coords[3]
            && coords[3] <= 1.0
        {
            out.insert(page as u32, [coords[0], coords[1], coords[2], coords[3]]);
        }
    }
    out
}

/// Crop a localized glare region (`area < 0.70`) from a PNG page image with
/// fractional padding, returning PNG bytes for `rescue_region_crop()`.
pub fn crop_png_norm(png_bytes: &[u8], bbox: [f64; 4], pad: f64) -> Option<Vec<u8>> {
    let [x0, y0, x1, y1] = bbox;
    if !(0.0 <= x0 && x0 < x1 && x1 <= 1.0 && 0.0 <= y0 && y0 < y1 && y1 <= 1.0) {
        return None;
    }
    if (x1 - x0) * (y1 - y0) >= 0.70 {
        return None;
    }
    let img = image::load_from_memory(png_bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w < 16 || h < 16 {
        return None;
    }
    let px0 = ((x0 - pad).clamp(0.0, 1.0) * w as f64).floor() as u32;
    let py0 = ((y0 - pad).clamp(0.0, 1.0) * h as f64).floor() as u32;
    let px1 = ((x1 + pad).clamp(0.0, 1.0) * w as f64).ceil() as u32;
    let py1 = ((y1 + pad).clamp(0.0, 1.0) * h as f64).ceil() as u32;
    let cw = px1.saturating_sub(px0).min(w.saturating_sub(px0));
    let ch = py1.saturating_sub(py0).min(h.saturating_sub(py0));
    if cw < 8 || ch < 8 {
        return None;
    }
    let cropped = img.crop_imm(px0, py0, cw, ch);
    let mut out = std::io::Cursor::new(Vec::new());
    cropped.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

pub fn rescue_path(book_dir: &Path) -> PathBuf {
    book_dir.join("rescue.json")
}

pub fn read_rescues(book_dir: &Path) -> Result<Vec<RescuePage>> {
    let path = rescue_path(book_dir);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(crate::fsutil::strip_bom(&text))?)
}

pub fn write_rescues(book_dir: &Path, pages: &[RescuePage]) -> Result<()> {
    let mut pages = pages.to_vec();
    pages.sort_by_key(|page| page.page);
    write_json_atomic(&rescue_path(book_dir), &pages)
}

pub fn upsert_rescue(pages: &mut Vec<RescuePage>, page: RescuePage) {
    if let Some(existing) = pages.iter_mut().find(|item| item.page == page.page) {
        *existing = page;
    } else {
        pages.push(page);
    }
}

/// Replace failed-OCR pages in `pages` with rescued text and append rescued
/// pages missing from `blocks.jsonl`. Returns true when any rescue applied.
pub fn apply_rescued_pages(book_dir: &Path, pages: &mut Vec<PageDoc>) -> bool {
    let Ok(rescues) = read_rescues(book_dir) else {
        return false;
    };
    if rescues.is_empty() {
        return false;
    }
    let signatures = page_signatures(book_dir);
    let mut by_page: HashMap<u32, &RescuePage> = HashMap::new();
    for rescue in rescues
        .iter()
        .filter(|rescue| rescue_is_current(rescue, &signatures))
    {
        by_page.insert(rescue.page, rescue);
    }
    let mut applied = false;
    for page in pages.iter_mut() {
        if let Some(rescue) = by_page.get(&page.page) {
            page.blocks = rescue_blocks(rescue);
            page.ocr = true;
            applied = true;
        }
    }
    let existing: HashSet<u32> = pages.iter().map(|page| page.page).collect();
    for rescue in rescues.iter() {
        if existing.contains(&rescue.page) || !rescue_is_current(rescue, &signatures) {
            continue;
        }
        pages.push(PageDoc {
            page: rescue.page,
            printed_page: None,
            ocr: true,
            width: 0.0,
            height: 0.0,
            blocks: rescue_blocks(rescue),
        });
        applied = true;
    }
    if applied {
        pages.sort_by_key(|page| page.page);
    }
    applied
}

fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    let trimmed = line.trim();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?.strip_prefix(' ')?.trim();
    if rest.is_empty() {
        return None;
    }
    Some((hashes as u8, rest))
}

fn is_pipe_table_row(line: &str) -> Option<usize> {
    let trimmed = line.trim();
    if !(trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 3) {
        return None;
    }
    let cols = trimmed[1..trimmed.len() - 1].split('|').count();
    (cols >= 2).then_some(cols)
}

/// Split a rescued page into structural `Block`s when it contains strict ATX
/// Markdown headings (`# Title`) or pipe-delimited Markdown tables. Pure
/// plain-text rescues stay a single block with the legacy `rescue-p{:04}` id.
fn rescue_blocks(rescue: &RescuePage) -> Vec<Block> {
    let cleaned = clean_rescue_markdown(&rescue.text);
    let lines: Vec<&str> = cleaned.lines().collect();
    let mut blocks: Vec<(String, bool, u8, bool)> = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let flush_para = |para: &mut Vec<&str>, out: &mut Vec<(String, bool, u8, bool)>| {
        let text = para.join("\n").trim().to_string();
        para.clear();
        if !text.is_empty() {
            out.push((text, false, 0, false));
        }
    };

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((level, title)) = parse_atx_heading(line) {
            flush_para(&mut para, &mut blocks);
            blocks.push((title.to_string(), true, level, false));
            i += 1;
            continue;
        }
        if let Some(cols) = is_pipe_table_row(line) {
            let mut j = i + 1;
            while j < lines.len() && is_pipe_table_row(lines[j]) == Some(cols) {
                j += 1;
            }
            if j - i >= 2 {
                flush_para(&mut para, &mut blocks);
                blocks.push((lines[i..j].join("\n"), false, 0, true));
                i = j;
                continue;
            }
        }
        if line.trim().is_empty() {
            flush_para(&mut para, &mut blocks);
        } else {
            para.push(line);
        }
        i += 1;
    }
    flush_para(&mut para, &mut blocks);

    let has_structure = blocks
        .iter()
        .any(|(_, heading, _, is_table)| *heading || *is_table);
    if !has_structure || blocks.len() <= 1 {
        let (heading, level, is_table) = blocks
            .first()
            .map(|(_, h, l, t)| (*h, *l, *t))
            .unwrap_or((false, 0, false));
        let text = if heading && blocks.len() == 1 {
            blocks[0].0.clone()
        } else {
            cleaned
        };
        return vec![Block {
            block_id: Some(format!("rescue-p{:04}", rescue.page)),
            text,
            size: 0.0,
            bold: heading,
            heading,
            level,
            is_table,
        }];
    }
    blocks
        .into_iter()
        .enumerate()
        .map(|(idx, (text, heading, level, is_table))| Block {
            block_id: Some(format!("rescue-p{:04}-b{:02}", rescue.page, idx + 1)),
            text,
            size: 0.0,
            bold: heading,
            heading,
            level,
            is_table,
        })
        .collect()
}

/// Strip Markdown syntax that VLM rescues use for structure (ATX heading
/// markers, emphasis, horizontal rules) before heuristic scoring. The stored
/// transcription keeps the markup so block parsing can recover headings and
/// tables; scoring should judge content rather than punctuation.
fn is_markdown_rule(trimmed: &str) -> bool {
    trimmed.chars().count() >= 3
        && trimmed.chars().any(|ch| matches!(ch, '-' | '*' | '_'))
        && trimmed
            .chars()
            .all(|ch| matches!(ch, '-' | '*' | '_' | ' '))
}

/// Normalize VLM rescue Markdown before block parsing and scoring: drop
/// horizontal rules and inline emphasis markers while keeping ATX headings and
/// pipe-table rows intact.
pub fn clean_rescue_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if is_markdown_rule(line.trim()) {
            continue;
        }
        let cleaned = line.replace("**", "").replace("__", "");
        out.push_str(&cleaned);
        out.push('\n');
    }
    out.trim_end_matches('\n').to_string()
}

/// Strip Markdown syntax that VLM rescues use for structure (ATX heading
/// markers, emphasis, horizontal rules) before heuristic scoring. The stored
/// transcription keeps heading/table markup so block parsing can recover
/// structure; scoring should judge content rather than punctuation.
fn scoring_text(text: &str) -> String {
    let normalized = clean_rescue_markdown(text);
    let mut out = String::with_capacity(normalized.len());
    for line in normalized.lines() {
        let trimmed = line.trim();
        let content = trimmed.trim_start_matches('#').trim_start();
        let content = content
            .strip_prefix("- ")
            .or_else(|| content.strip_prefix("* "))
            .or_else(|| content.strip_prefix("+ "))
            .unwrap_or(content);
        if content.is_empty() {
            continue;
        }
        out.push_str(content.trim());
        out.push('\n');
    }
    out.trim().to_string()
}
fn content_tokens(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| token.chars().count() >= 2 || token.chars().any(|ch| ch.is_ascii_digit()))
        .map(str::to_lowercase)
        .collect()
}

/// Fraction of baseline token occurrences and distinct token kinds that the
/// candidate also contains. Used to stop an attractive but truncated rescue
/// from dropping captions, margin notes or whole columns.
fn baseline_coverage(existing: &str, candidate: &str) -> (f32, f32) {
    let base = content_tokens(existing);
    if base.is_empty() {
        return (1.0, 1.0);
    }
    let candidate_tokens: std::collections::HashSet<String> =
        content_tokens(candidate).into_iter().collect();
    let covered = base
        .iter()
        .filter(|token| candidate_tokens.contains(*token))
        .count();
    let unique: std::collections::HashSet<&String> = base.iter().collect();
    let covered_kinds = unique
        .iter()
        .filter(|token| candidate_tokens.contains(**token))
        .count();
    (
        covered as f32 / base.len() as f32,
        covered_kinds as f32 / unique.len() as f32,
    )
}

/// Deterministic heuristic score (`0.0..=1.0`) for comparing baseline OCR text
/// against a VLM rescue candidate without running another model.
/// Rewards readable word coverage and alphanumeric cleanliness while penalizing
/// symbol soup, single-letter texture noise, repeated lines, and glued tokens.
pub fn rescue_text_quality_score(text: &str) -> f32 {
    let cleaned = scoring_text(text);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    let chars = trimmed.chars().count();
    let alnum = trimmed.chars().filter(|ch| ch.is_alphanumeric()).count();
    if alnum == 0 {
        return 0.0;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.is_empty() {
        return 0.0;
    }

    let alnum_ratio = (alnum as f32 / chars as f32).clamp(0.0, 1.0);
    // Word plausibility: tokens with >= 2 alphabetic chars or digits.
    let plausible = words
        .iter()
        .filter(|w| {
            let alpha = w.chars().filter(|c| c.is_alphabetic()).count();
            alpha >= 2 || w.chars().any(|c| c.is_ascii_digit())
        })
        .count();
    let word_ratio = plausible as f32 / words.len() as f32;

    // Penalize implausibly glued long non-URL tokens (>= 32 letters with no
    // break so real German compounds like Wiedervereinigungsvertrag pass, or
    // >= 20 letters with an internal lowercase->uppercase boundary).
    let glued = words
        .iter()
        .filter(|w| {
            if w.contains("http") || w.contains('/') || w.contains('-') {
                return false;
            }
            let alpha = w.chars().filter(|c| c.is_alphabetic()).count();
            if alpha >= 32 {
                return true;
            }
            alpha >= 20
                && w.chars()
                    .zip(w.chars().skip(1))
                    .any(|(prev, next)| prev.is_lowercase() && next.is_uppercase())
        })
        .count();
    let glued_penalty = (glued as f32 / words.len() as f32 * 2.0).min(0.40);

    // Penalize repeated consecutive non-empty lines (VLM hallucination loop).
    let mut prev = "";
    let mut max_repeat = 0usize;
    let mut repeat = 0usize;
    for line in trimmed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line == prev {
            repeat += 1;
            max_repeat = max_repeat.max(repeat);
        } else {
            repeat = 0;
            prev = line;
        }
    }
    let repeat_penalty = if max_repeat >= 3 {
        ((max_repeat - 2) as f32 * 0.15).min(0.60)
    } else {
        0.0
    };

    // Mild length saturation: tiny 1-2 word fragments score below full pages,
    // while normal pages plateau by ~250 chars so verbosity doesn't dominate.
    let length_factor = (chars as f32 / 250.0).min(1.0);
    let raw = 0.45 * word_ratio + 0.35 * alnum_ratio + 0.20 * length_factor;
    (raw - glued_penalty - repeat_penalty).clamp(0.0, 1.0)
}

/// Accept a VLM rescue candidate only if it is readable and does not regress
/// below the existing OCR text by more than a small tie tolerance.
pub fn should_accept_rescue(existing_ocr: &str, candidate: &str) -> bool {
    let cand_score = rescue_text_quality_score(candidate);
    if cand_score < 0.30 {
        return false;
    }
    let existing_trimmed = existing_ocr.trim();
    if existing_trimmed.is_empty() {
        return true;
    }
    let base_score = rescue_text_quality_score(existing_trimmed);
    let base_chars = existing_trimmed.chars().count();
    let cand_chars = candidate.trim().chars().count();
    // Require clear non-regression; when existing text is already high quality
    // (>= 0.80), demand a strict improvement OR a clean, substantially more
    // complete transcription (e.g. glare erased half of the page while the
    // visible half scored >= 0.80).
    if base_score >= 0.80 {
        let much_more_complete = cand_score >= 0.80
            && cand_chars >= base_chars.saturating_add(150)
            && cand_chars.saturating_mul(2) >= base_chars.saturating_mul(3);
        much_more_complete || cand_score > base_score + 0.02
    } else {
        // Length saturates at ~250 chars, so allow a clean, substantially more
        // complete transcription to replace partial/truncated baseline OCR.
        let much_more_complete = cand_score >= 0.75
            && cand_chars >= base_chars.saturating_add(150)
            && cand_chars.saturating_mul(2) >= base_chars.saturating_mul(3);
        much_more_complete || cand_score + 0.02 >= base_score
    }
}

fn normalized_edge_line(line: &str) -> String {
    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Remove duplicated top/bottom running headers/footers shared with the
/// baseline (or repeated as both edges of the candidate) before measuring
/// rescue length or numeric gain.
fn strip_running_headers_footers(existing: &str, candidate: &str) -> (String, String) {
    fn edges(text: &str) -> Vec<String> {
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let mut out = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if index < 2 || index + 2 >= lines.len() {
                let normalized = normalized_edge_line(line);
                if !normalized.is_empty() && normalized.chars().count() <= 160 {
                    out.push(normalized);
                }
            }
        }
        out
    }
    let base_edges: std::collections::HashSet<String> = edges(existing).into_iter().collect();
    let cand_edges: std::collections::HashSet<String> = edges(candidate).into_iter().collect();
    let mut strip: std::collections::HashSet<String> =
        base_edges.intersection(&cand_edges).cloned().collect();
    let cand_lines: Vec<&str> = candidate
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if cand_lines.len() >= 4 {
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for line in cand_lines
            .iter()
            .take(2)
            .chain(cand_lines.iter().skip(cand_lines.len().saturating_sub(2)))
        {
            let normalized = normalized_edge_line(line);
            if !normalized.is_empty() && normalized.chars().count() <= 160 {
                *counts.entry(normalized).or_default() += 1;
            }
        }
        for (line, count) in counts {
            if count >= 2 {
                strip.insert(line);
            }
        }
    }
    let clean = |text: &str| -> String {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !strip.contains(&normalized_edge_line(line)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    (clean(existing), clean(candidate))
}

/// Remove confirmed duplicated top/bottom running header/footer lines from a
/// rescue transcription before persisting it to `rescue.json`.
pub fn strip_running_header_footer_duplicates(candidate: &str) -> String {
    let lines: Vec<&str> = candidate
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() < 4 {
        return candidate.trim().to_string();
    }
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for line in lines
        .iter()
        .take(2)
        .chain(lines.iter().skip(lines.len().saturating_sub(2)))
    {
        let normalized = normalized_edge_line(line);
        if !normalized.is_empty() && normalized.chars().count() <= 160 {
            *counts.entry(normalized).or_default() += 1;
        }
    }
    let strip: std::collections::HashSet<String> = counts
        .into_iter()
        .filter_map(|(line, count)| (count >= 2).then_some(line))
        .collect();
    if strip.is_empty() {
        return candidate.trim().to_string();
    }
    let cleaned = lines
        .into_iter()
        .filter(|line| !strip.contains(&normalized_edge_line(line)))
        .collect::<Vec<_>>()
        .join("\n");
    if cleaned.trim().is_empty() {
        candidate.trim().to_string()
    } else {
        cleaned
    }
}

fn numeric_math_tokens(text: &str) -> std::collections::HashSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = std::collections::HashSet::new();
    let math_chars = "=+×÷±≤≥√∑∫∂∇∞≈≠<>^_°αβγδεζηθλμνξπρστυφχψωΔΣΠΩ";
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_ascii_digit() {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_digit()
                    || ((chars[index] == '.' || chars[index] == ',')
                        && index + 1 < chars.len()
                        && chars[index + 1].is_ascii_digit()))
            {
                index += 1;
            }
            tokens.insert(chars[start..index].iter().collect::<String>());
            continue;
        }
        if ch == '\\' {
            let start = index;
            index += 1;
            while index < chars.len() && chars[index].is_ascii_alphabetic() {
                index += 1;
            }
            if index > start + 1 {
                tokens.insert(
                    chars[start..index]
                        .iter()
                        .collect::<String>()
                        .to_lowercase(),
                );
            }
            continue;
        }
        if math_chars.contains(ch) {
            tokens.insert(ch.to_string());
        }
        index += 1;
    }
    tokens
}

fn repeated_line_ratio(text: &str) -> f32 {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return 0.0;
    }
    let unique: std::collections::HashSet<&str> = lines.iter().copied().collect();
    (lines.len() - unique.len()) as f32 / lines.len() as f32
}

fn repeated_six_gram_ratio(text: &str) -> f32 {
    let tokens: Vec<String> = content_tokens(text);
    if tokens.len() < 6 {
        return 0.0;
    }
    let total = tokens.len() - 5;
    let mut unique = std::collections::HashSet::new();
    for window in tokens.windows(6) {
        unique.insert(window.to_vec());
    }
    (total - unique.len()) as f32 / total as f32
}

fn formula_loss_length_ok(
    base_chars: usize,
    cand_chars: usize,
    empty_formula_items: usize,
) -> bool {
    base_chars < 200
        || empty_formula_items >= 3
        || cand_chars.saturating_mul(2) <= base_chars.saturating_mul(5)
}

fn formula_loss_rescue_acceptable(
    existing_ocr: &str,
    candidate: &str,
    empty_formula_items: usize,
) -> bool {
    let (base_clean, cand_clean) = strip_running_headers_footers(existing_ocr, candidate);
    let base_trimmed = base_clean.trim();
    let cand_trimmed = cand_clean.trim();
    if cand_trimmed.is_empty() {
        return false;
    }
    if rescue_text_quality_score(cand_trimmed) < 0.55 {
        return false;
    }
    if repeated_line_ratio(cand_trimmed) > 0.15 || repeated_six_gram_ratio(cand_trimmed) > 0.15 {
        return false;
    }
    let (token_coverage, kind_coverage) = baseline_coverage(base_trimmed, cand_trimmed);
    if token_coverage < 0.85 || kind_coverage < 0.80 {
        return false;
    }
    let base_chars = base_trimmed.chars().count();
    let cand_chars = cand_trimmed.chars().count();
    if !formula_loss_length_ok(base_chars, cand_chars, empty_formula_items) {
        return false;
    }
    let base_tokens = numeric_math_tokens(base_trimmed);
    let cand_tokens = numeric_math_tokens(cand_trimmed);
    let new_tokens = cand_tokens.difference(&base_tokens).count();
    if new_tokens < 3 {
        return false;
    }
    let baseline_has_numbers = base_tokens
        .iter()
        .any(|token| token.chars().any(|ch| ch.is_ascii_digit()));
    if !baseline_has_numbers {
        let new_numeric = cand_tokens
            .difference(&base_tokens)
            .filter(|token| token.chars().any(|ch| ch.is_ascii_digit()))
            .count();
        if new_numeric == 0 {
            return false;
        }
    }
    let baseline_multi_digit: Vec<&String> = base_tokens
        .iter()
        .filter(|token| token.chars().filter(|ch| ch.is_ascii_digit()).count() >= 2)
        .collect();
    if !baseline_multi_digit.is_empty() {
        let kept = baseline_multi_digit
            .iter()
            .filter(|token| cand_tokens.contains(**token))
            .count();
        let strict_ratio_ok = (kept as f32 / baseline_multi_digit.len() as f32) >= 0.90;
        // Small baselines (4..=10 multi-digit tokens) cannot express "95%"
        // under a 0.90 cutoff: losing one of six tokens drops the ratio to
        // 0.833. Allow exactly one miss only when the candidate adds strong
        // net-new distinct numeric/math content, and never when the miss looks
        // like a near-identical digit-substitution drift of a new token.
        let missed_tokens: Vec<&&String> = baseline_multi_digit
            .iter()
            .filter(|token| !cand_tokens.contains(**token))
            .collect();
        let small_denominator_ok = (4..=10).contains(&baseline_multi_digit.len())
            && missed_tokens.len() <= 1
            && new_tokens >= 4
            && missed_tokens.iter().all(|missed| {
                !missed_token_looks_like_numeric_drift(missed, &base_tokens, &cand_tokens)
            });
        if !strict_ratio_ok && !small_denominator_ok {
            return false;
        }
    }
    true
}

fn missed_token_looks_like_numeric_drift(
    missed: &str,
    base_tokens: &HashSet<String>,
    cand_tokens: &HashSet<String>,
) -> bool {
    if !missed.chars().any(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let missed_chars: Vec<char> = missed.chars().collect();
    cand_tokens.iter().any(|token| {
        if base_tokens.contains(token) || !token.chars().any(|ch| ch.is_ascii_digit()) {
            return false;
        }
        let cand_chars: Vec<char> = token.chars().collect();
        cand_chars.len() == missed_chars.len()
            && cand_chars
                .iter()
                .zip(missed_chars.iter())
                .filter(|(a, b)| a != b)
                .count()
                <= 1
    })
}

/// Scanned STEM pages have garbled OCR baselines, so strict baseline token and
/// number preservation would reject a clean VLM rescue. Judge them by the
/// regular readability/improvement gate plus hallucination loop caps.
fn degraded_formula_loss_rescue_acceptable(
    existing_ocr: &str,
    candidate: &str,
    empty_formula_items: usize,
) -> bool {
    let (base_clean, cand_clean) = strip_running_headers_footers(existing_ocr, candidate);
    let base_trimmed = base_clean.trim();
    let cand_trimmed = cand_clean.trim();
    if cand_trimmed.is_empty() || rescue_text_quality_score(cand_trimmed) < 0.55 {
        return false;
    }
    if repeated_line_ratio(cand_trimmed) > 0.15 || repeated_six_gram_ratio(cand_trimmed) > 0.15 {
        return false;
    }
    let base_chars = base_trimmed.chars().count();
    let cand_chars = cand_trimmed.chars().count();
    if !formula_loss_length_ok(base_chars, cand_chars, empty_formula_items) {
        return false;
    }
    should_accept_rescue(base_trimmed, cand_trimmed)
}

/// Accept a rescue for a flagged page when the regular score comparison is
/// inconclusive but the transcription demonstrably fixes page layout without
/// dropping baseline content. Very short baseline fragments are judged by
/// readable growth instead, because their ratio-based score is artificially
/// high (a 7-character heading scores 0.76 while conveying almost nothing).
pub fn should_accept_page_rescue(existing_ocr: &str, candidate: &str, reasons: &[String]) -> bool {
    should_accept_page_rescue_with_context(existing_ocr, candidate, reasons, 0, false)
}

/// Like [`should_accept_page_rescue`], with page-specific formula metadata.
/// `empty_formula_items` relaxes the 2.5x length cap when a page has at least
/// three empty Docling formula items; `baseline_is_ocr` selects the degraded-OCR
/// branch instead of strict born-digital baseline preservation.
pub fn should_accept_page_rescue_with_context(
    existing_ocr: &str,
    candidate: &str,
    reasons: &[String],
    empty_formula_items: usize,
    baseline_is_ocr: bool,
) -> bool {
    if reasons.iter().any(|reason| reason == "formula_loss") {
        let degraded = baseline_is_ocr
            || reasons.iter().any(|reason| {
                matches!(
                    reason.as_str(),
                    "needs_ocr"
                        | "sparse_text"
                        | "low_confidence"
                        | "layout_fragmented"
                        | "reading_order"
                )
            });
        return if degraded {
            degraded_formula_loss_rescue_acceptable(existing_ocr, candidate, empty_formula_items)
        } else {
            formula_loss_rescue_acceptable(existing_ocr, candidate, empty_formula_items)
        };
    }
    if should_accept_rescue(existing_ocr, candidate) {
        return true;
    }
    let cand_score = rescue_text_quality_score(candidate);
    if cand_score < 0.30 {
        return false;
    }
    let existing_trimmed = existing_ocr.trim();
    if existing_trimmed.is_empty() {
        return true;
    }
    let base_chars = existing_trimmed.chars().count();
    let base_tokens = content_tokens(existing_trimmed);
    let cand_chars = candidate.trim().chars().count();
    if base_chars < 24 || base_tokens.len() < 4 {
        let (_, kind_coverage) = baseline_coverage(existing_trimmed, candidate);
        return cand_chars >= base_chars + 8 && (base_tokens.is_empty() || kind_coverage >= 0.5);
    }
    let layout_issue = reasons.iter().any(|reason| {
        matches!(
            reason.as_str(),
            "layout_fragmented" | "reading_order" | "needs_ocr" | "sparse_text"
        )
    });
    if !layout_issue || cand_score < 0.80 {
        return false;
    }
    let (token_coverage, kind_coverage) = baseline_coverage(existing_trimmed, candidate);
    token_coverage >= 0.85 && kind_coverage >= 0.80
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> PageDoc {
        PageDoc {
            page: 1,
            printed_page: None,
            ocr: true,
            width: 100.0,
            height: 100.0,
            blocks: vec![Block {
                block_id: Some("b1".into()),
                text: text.into(),
                size: 10.0,
                bold: false,
                heading: false,
                level: 0,
                is_table: false,
            }],
        }
    }

    #[test]
    fn stale_rescue_signature_does_not_mask_improved_ocr() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":20.0}]}"#,
        )
        .unwrap();
        let signature = page_signature(dir.path(), 1).unwrap();
        std::fs::write(
            dir.path().join("rescue.json"),
            serde_json::to_string(&vec![RescuePage {
                page: 1,
                text: "Rescued text".into(),
                model: "vision".into(),
                ai_generated: true,
                reviewed: false,
                created_at: "test".into(),
                page_signature: Some(signature),
            }])
            .unwrap(),
        )
        .unwrap();
        let mut pages = vec![page("garbled old OCR")];
        assert!(apply_rescued_pages(dir.path(), &mut pages));
        assert_eq!(pages[0].blocks[0].text, "Rescued text");

        // A later re-extraction produced clean text with different stats: the
        // stale rescue is ignored, and no rescue actually applied.
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":500,"needs_ocr":false,"ocr":false,"ocr_confidence":96.0}]}"#,
        )
        .unwrap();
        let mut pages = vec![page("Clean new OCR text")];
        assert!(!apply_rescued_pages(dir.path(), &mut pages));
        assert_eq!(pages[0].blocks[0].text, "Clean new OCR text");
    }

    #[test]
    fn stale_signed_rescue_is_replaced_when_page_confidence_changes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":20.0}]}"#,
        )
        .unwrap();
        let old_signature = page_signature(dir.path(), 1).unwrap();
        let record = RescuePage {
            page: 1,
            text: "Old rescue".into(),
            model: "vision".into(),
            ai_generated: true,
            reviewed: false,
            created_at: "then".into(),
            page_signature: Some(old_signature),
        };
        // Same stats: current, so the index applies it.
        let signatures = page_signatures(dir.path());
        assert!(rescue_is_current(&record, &signatures));

        // Confidence 20 -> 30 changes the signature.
        std::fs::write(
            dir.path().join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":10,"needs_ocr":true,"ocr":true,"ocr_confidence":30.0}]}"#,
        )
        .unwrap();
        let signatures = page_signatures(dir.path());
        assert!(!rescue_is_current(&record, &signatures));

        let mut pages = vec![page("garbled old OCR")];
        assert!(!apply_rescued_pages(dir.path(), &mut pages));
        assert_eq!(pages[0].blocks[0].text, "garbled old OCR");
    }

    #[test]
    fn rescue_quality_gate_rejects_noise_and_protects_clean_ocr() {
        let garbage = "| > > > D P > F > D > x x | } { % $";
        let clean = "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989. Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit. Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven.";
        let short_loop = "Heading\nHeading\nHeading\nHeading\nHeading\nHeading";

        assert!(rescue_text_quality_score(clean) > 0.80);
        assert!(rescue_text_quality_score(garbage) < 0.45);
        assert!(rescue_text_quality_score(short_loop) < rescue_text_quality_score(clean));

        // Good rescue replaces garbage OCR
        assert!(should_accept_rescue(garbage, clean));
        // Garbage rescue never replaces clean OCR or even empty text
        assert!(!should_accept_rescue(clean, garbage));
        assert!(!should_accept_rescue("", "!!!"));
        // Slightly weaker AI paraphrase does not replace already-clean OCR
        assert!(!should_accept_rescue(clean, "Die Mauer stand in Berlin."));
    }

    #[test]
    fn rescue_quality_gate_respects_german_compounds_and_completeness() {
        let compound_page = "Der Wiedervereinigungsvertrag und das Bundesverfassungsgericht regelten den Sozialversicherungsbeitrag nach der Unabhängigkeitserklärung in den Bundesländern.";
        let normal_page = "Der Vertrag und das Gericht regelten den Beitrag nach dem Beschluss in den Ländern des Bundes und der Gemeinden mit ihren Behörden.";
        assert!(
            rescue_text_quality_score(compound_page) > 0.80,
            "legitimate German compounds must not trigger glued-word penalty: {}",
            rescue_text_quality_score(compound_page)
        );
        assert!(
            (rescue_text_quality_score(compound_page) - rescue_text_quality_score(normal_page))
                .abs()
                < 0.10
        );
        let glued_camel = "ThisIsClearlyGluedTextWithoutSpacesBetweenMultipleWords";
        assert!(rescue_text_quality_score(glued_camel) < rescue_text_quality_score(normal_page));

        // Partial/noisy baseline OCR (260+ chars, score < 0.80) should accept a
        // much more complete clean VLM transcription even though length_factor
        // saturates at 250.
        let partial_base = "| a b Die Mauer wurde 1961 gebaut. # c d Die Stadt war geteilt. > e f Menschen lebten an der Grenze. $ g h Viele Familien wurden getrennt und konnten sich Jahre nicht sehen. % i j Die Teilung prägte den Alltag. ! k l Quellen zeigen Ost und West in Berlin.";
        assert!(partial_base.chars().count() >= 250);
        let partial_score = rescue_text_quality_score(partial_base);
        assert!(
            partial_score < 0.80,
            "expected noisy partial OCR < 0.80, got {partial_score}"
        );
        let full_clean = format!(
            "{} {} {}",
            "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989.",
            "Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit.",
            "Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven aus Ost- und West-Berlin, darunter Berichte von Zeitzeugen, Fotos vom Grenzübergang Bornholmer Straße sowie Auszüge aus Verträgen und Reden der damaligen Politiker."
        );
        assert!(full_clean.chars().count() >= partial_base.chars().count() + 150);
        assert!(rescue_text_quality_score(&full_clean) >= 0.75);
        assert!(should_accept_rescue(partial_base, &full_clean));

        // Clean baseline OCR (>= 0.80) must NOT be replaced by a weaker
        // verbose candidate, protecting output quality against hallucination.
        let clean_base = "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989. Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit. Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven.";
        assert!(rescue_text_quality_score(clean_base) >= 0.80);
        let weaker_verbose = format!(
            "{full_clean} x y z | | | # # # > > > $ $ $ % % % x y z | | | # # # > > > $ $ $ % % %"
        );
        let weaker_score = rescue_text_quality_score(&weaker_verbose);
        assert!(
            weaker_score < rescue_text_quality_score(clean_base),
            "expected weaker verbose < clean base: {weaker_score}"
        );
        assert!(!should_accept_rescue(clean_base, &weaker_verbose));

        // Clean baseline OCR (>= 0.80) that was truncated by glare should accept
        // a clean (>= 0.80) transcription that is substantially more complete.
        assert!(rescue_text_quality_score(&full_clean) >= 0.80);
        assert!(full_clean.chars().count() >= clean_base.chars().count() + 150);
        assert!(should_accept_rescue(clean_base, &full_clean));

        // Structured Markdown rescue preserves headings and pipe tables while
        // keeping `#1` and plain-text rescues clean.
        let md_rescue = RescuePage {
            page: 8,
            text: "## Kapitel 3\n\nText #1 über die Mauer.\n\n| Jahr | Ereignis |\n| --- | --- |\n| 1961 | Mauerbau |".into(),
            model: "test-vlm".into(),
            ai_generated: true,
            reviewed: false,
            created_at: "2026-12-28T00:00:00Z".into(),
            page_signature: None,
        };
        let blocks = rescue_blocks(&md_rescue);
        assert_eq!(blocks.len(), 3);
        assert!(blocks[0].heading && blocks[0].level == 2);
        assert_eq!(blocks[0].block_id.as_deref(), Some("rescue-p0008-b01"));
        assert!(!blocks[1].heading && !blocks[1].is_table);
        assert!(blocks[2].is_table);
        assert!(crate::lookup::contains_transcription(&[blocks[0]
            .block_id
            .clone()
            .unwrap()]));
    }

    #[test]
    fn markdown_rescue_markup_does_not_lower_content_score() {
        let plain = "Die Berliner Mauer wurde 1961 errichtet und teilte die Stadt bis 1989. Millionen Menschen erlebten die Folgen im Alltag.";
        let markdown = "# Die Berliner Mauer\n\n**Q1** Die Berliner Mauer wurde 1961 errichtet und teilte die Stadt bis 1989.\n\n---\n\n- Millionen Menschen erlebten die Folgen im Alltag.";
        assert!(
            (rescue_text_quality_score(markdown) - rescue_text_quality_score(plain)).abs() < 0.02,
            "markdown score {} vs plain {}",
            rescue_text_quality_score(markdown),
            rescue_text_quality_score(plain)
        );
    }

    #[test]
    fn layout_page_rescue_accepts_complete_clean_order_and_rejects_truncation() {
        let baseline = "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989. Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit. Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven aus Ost- und West-Berlin.";
        let reordered = "# Die Berliner Mauer\n\n## Alltag\nDie Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989.\n\nMillionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit.\n\n---\n\n**Q1** Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven aus Ost- und West-Berlin.";
        let reasons = vec!["reading_order".to_string()];
        assert!(rescue_text_quality_score(baseline) >= 0.80);
        assert!(rescue_text_quality_score(reordered) >= 0.80);
        assert!(
            !should_accept_rescue(baseline, reordered),
            "old score-only gate should be inconclusive for near-equal layout rescues"
        );
        assert!(should_accept_page_rescue(baseline, reordered, &reasons));

        let truncated = "# Die Berliner Mauer\n\nDie Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989.";
        assert!(!should_accept_page_rescue(baseline, truncated, &reasons));
        assert!(!should_accept_page_rescue(baseline, reordered, &[]));
    }

    #[test]
    fn sparse_baseline_fragment_accepts_clean_longer_rescue() {
        let reasons = vec!["needs_ocr".into(), "sparse_text".into()];
        let rescue = "# 7. Fallbeispiel – Held oder Tyrann?";
        assert!(!should_accept_rescue("Tyrann?", rescue));
        assert!(should_accept_page_rescue("Tyrann?", rescue, &reasons));
        assert!(should_accept_page_rescue(
            "Tyrann?",
            "# 7. Fallbeispiel – Held oder Tyrann?\n\n1870\n1821.",
            &reasons
        ));
        assert!(!should_accept_page_rescue("Tyrann?", "!!!", &[]));
        assert!(!should_accept_page_rescue("Tyrann?", "", &[]));
    }

    #[test]
    fn formula_loss_rescue_accepts_formula_rich_candidate_without_score_increase() {
        let baseline = "Add the vector to the vector shown in Figure 5.25, using the steps above. The x-axis is along the east-west direction, and the y-axis is along the north-south directions. A person first walks in a direction north of east, represented by vector The person then walks in a direction north of east, represented by vector The components of and along the x- and y-axes represent walking due east and due north to get to the same ending point. We will solve for these components and then add them in the x-direction and y-direction to find the resultant.";
        let formulas = r#"\( A_x = A \cos \theta_A = (53.0 \, m)(\cos 20.0^\circ) = (53.0 \, m)(0.940) = 49.8 \, m \) \( B_x = B \cos \theta_B = (34.0 \, m)(\cos 63.0^\circ) = (34.0 \, m)(0.454) = 15.4 \, m \) \( A_y = A \sin \theta_A = (53.0 \, m)(\sin 20.0^\circ) = (53.0 \, m)(0.342) = 18.1 \, m \) \( B_y = B \sin \theta_B = (34.0 \, m)(\sin 63.0^\circ) = (34.0 \, m)(0.891) = 30.3 \, m \) \( R_x = A_x + B_x = 49.8 \, m + 15.4 \, m = 65.2 \, m \) \( R_y = A_y + B_y = 18.1 \, m + 30.3 \, m = 65.2 \, m + 48.4 \, m \)"#;
        let candidate = format!("{baseline} {formulas}");
        assert!(rescue_text_quality_score(baseline) >= 0.80);
        assert!(!should_accept_rescue(baseline, &candidate));
        let reasons = vec!["formula_loss".to_string()];
        assert!(should_accept_page_rescue(baseline, &candidate, &reasons));
        assert!(!should_accept_page_rescue(baseline, &candidate, &[]));
        let truncated = r"Add the vector to the vector shown in Figure 5.25, using the steps above. \( A_x = 49.8 \, m \)";
        assert!(!should_accept_page_rescue(baseline, truncated, &reasons));
        assert!(!should_accept_page_rescue(baseline, formulas, &reasons));
    }

    #[test]
    fn formula_loss_rejects_header_duplication_loops_and_number_drift() {
        let baseline = "Add the vector to the vector shown in Figure 5.25, using the steps above. The x-axis is along the east-west direction and the y-axis is along the north-south direction. The baseline keeps the numbers 53.0, 34.0, 49.8 and 15.4 intact for comparison.";
        let candidate = "Add the vector to the vector shown in Figure 5.25, using the steps above. The x-axis is along the east-west direction and the y-axis is along the north-south direction. The baseline keeps the numbers 53.0, 34.0, 49.8 and 15.4 intact for comparison. \\( A_x = 53.0 \\cos 20.0 = 49.8 \\) \\( B_x = 34.0 \\cos 63.0 = 15.4 \\) \\( R = 65.2 \\)";
        let reasons = vec!["formula_loss".to_string()];
        assert!(should_accept_page_rescue(baseline, candidate, &reasons));

        // Repeating a header line as both top and bottom edges must not be
        // counted as new numeric/length gain.
        let header = "Kapitel 13 Grenzwertsätze und Folgen 2026";
        let repeated_header = format!("{header}\n{baseline} 49.8 15.4 65.2\n{header}");
        assert!(!should_accept_page_rescue(
            baseline,
            &repeated_header,
            &reasons
        ));

        // Missing a baseline multi-digit number (49.8) blocks silent digit drift.
        let drifted = candidate.replace("49.8", "48.8");
        assert!(!should_accept_page_rescue(baseline, &drifted, &reasons));

        // >15% repeated lines or 6-grams are rejected.
        let looped = format!(
            "{baseline} Die Formel gilt immer wieder. Die Formel gilt immer wieder. Die Formel gilt immer wieder. Die Formel gilt immer wieder. Die Formel gilt immer wieder."
        );
        assert!(!should_accept_page_rescue(baseline, &looped, &reasons));
    }

    #[test]
    fn formula_loss_rejects_overlong_candidate_unless_short_or_many_empty_formulas() {
        let baseline = "A clean prose page with stable numbers 12.5 and 34.0 explains the context for the values in the table. The accompanying sentences describe the experiment, the measurement setup, and the conditions under which the table was recorded so the baseline page is long enough for the cap.";
        let filler = (0..180)
            .map(|index| format!("filler{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        let huge = format!("{baseline} {filler} 12.5 34.0 56.7 78.9 90.1");
        let reasons = vec!["formula_loss".to_string()];
        assert!(!should_accept_page_rescue(baseline, &huge, &reasons));
        assert!(formula_loss_rescue_acceptable(baseline, &huge, 3));
        // Short baselines are exempt from the 2.5x cap.
        let short = "Value 53.0 m and 49.8 m";
        let short_candidate = format!(
            "{short}\nalpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu = + × 34.0 20.0"
        );
        assert!(formula_loss_rescue_acceptable(short, &short_candidate, 0));
    }

    #[test]
    fn formula_context_uses_empty_formula_count_and_degraded_ocr_branch() {
        let baseline = "A clean prose page with stable numbers 12.5 and 34.0 explains the context for the values in the table. The accompanying sentences describe the experiment, the measurement setup, and the conditions under which the table was recorded so the baseline page is long enough for the cap.";
        let filler = (0..180)
            .map(|index| format!("filler{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        let huge = format!("{baseline} {filler} 12.5 34.0 56.7 78.9 90.1");
        let reasons = vec!["formula_loss".to_string()];
        assert!(!should_accept_page_rescue_with_context(
            baseline, &huge, &reasons, 0, false
        ));
        assert!(should_accept_page_rescue_with_context(
            baseline, &huge, &reasons, 3, false
        ));

        let garbled = "Garble xqzz qwerty 53.0 m zzzz 34.0 m blargh tttt";
        let clean = "A clean transcription of the worked example uses 53.0 m and 34.0 m and recovers the missing values 49.8 m, 15.4 m and 65.2 m with clear sentences about vector components and directions.";
        let degraded_reasons = vec!["formula_loss".to_string(), "needs_ocr".to_string()];
        assert!(should_accept_page_rescue_with_context(
            garbled,
            clean,
            &degraded_reasons,
            0,
            true
        ));
        let strict_reasons = vec!["formula_loss".to_string()];
        assert!(!should_accept_page_rescue_with_context(
            garbled,
            clean,
            &strict_reasons,
            0,
            false
        ));
    }

    fn nums(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    fn formula_small_denominator_case(
        baseline_numbers: &[String],
        kept: usize,
        new_numbers: &[String],
    ) -> (String, String) {
        let prose = "The physics worked example explains vector components, directions, measurements, and the resulting values in clear sentences for students reviewing each calculation step carefully.";
        let baseline = format!(
            "{prose} The recorded baseline values are {} and remain part of the original text.",
            baseline_numbers.join(", ")
        );
        let kept_values = baseline_numbers[..kept].join(", ");
        let candidate = format!(
            "{prose} The recorded baseline values are {kept_values} and remain part of the original text. Additional recovered values {} complete the missing equations and measurements.",
            new_numbers.join(", ")
        );
        (baseline, candidate)
    }

    #[test]
    fn formula_loss_small_denominator_allows_one_miss_with_strong_new_numeric_gain() {
        let baseline_numbers = nums(&["10.1", "11.2", "12.3", "13.4", "14.5", "15.6"]);
        let four_new = nums(&["81.1", "82.2", "83.3", "84.4"]);
        let (baseline, candidate) = formula_small_denominator_case(&baseline_numbers, 5, &four_new);
        assert!(formula_loss_rescue_acceptable(&baseline, &candidate, 0));

        let three_new = nums(&["81.1", "82.2", "83.3"]);
        let (baseline, candidate) =
            formula_small_denominator_case(&baseline_numbers, 5, &three_new);
        assert!(!formula_loss_rescue_acceptable(&baseline, &candidate, 0));

        let six_new = nums(&["81.1", "82.2", "83.3", "84.4", "85.5", "86.6"]);
        let (baseline, candidate) = formula_small_denominator_case(&baseline_numbers, 4, &six_new);
        assert!(!formula_loss_rescue_acceptable(&baseline, &candidate, 0));
    }

    #[test]
    fn formula_loss_small_denominator_handles_ten_token_baseline_and_large_strict_cutoff() {
        let ten_numbers = nums(&[
            "10.1", "11.2", "12.3", "13.4", "14.5", "15.6", "16.7", "17.8", "18.9", "19.1",
        ]);
        let new_numbers = nums(&["81.1", "82.2", "83.3", "84.4"]);
        let (baseline, candidate) = formula_small_denominator_case(&ten_numbers, 9, &new_numbers);
        assert!(formula_loss_rescue_acceptable(&baseline, &candidate, 0));

        let (baseline, candidate) = formula_small_denominator_case(&ten_numbers, 8, &new_numbers);
        assert!(!formula_loss_rescue_acceptable(&baseline, &candidate, 0));

        let twenty_numbers: Vec<String> = (0..20)
            .map(|index| format!("{}.{}", 30 + index, (index % 9) + 1))
            .collect();
        let five_new = nums(&["91.1", "92.2", "93.3", "94.4", "95.5"]);
        let (baseline, candidate) = formula_small_denominator_case(&twenty_numbers, 17, &five_new);
        assert!(!formula_loss_rescue_acceptable(&baseline, &candidate, 0));
    }

    #[test]
    fn formula_loss_zero_multi_digit_baseline_keeps_existing_behavior() {
        let prose = "The physics worked example explains vector components, directions, measurements, and the resulting values in clear sentences for students reviewing each calculation step carefully.";
        let baseline =
            format!("{prose} Single digit values 1, 2 and 3 are present in the baseline sentence.");
        let enough_new = format!(
            "{prose} Single digit values 1, 2 and 3 are present in the baseline sentence. New values 81.1, 82.2 and 83.3 were recovered."
        );
        assert!(formula_loss_rescue_acceptable(&baseline, &enough_new, 0));

        let too_few_new = format!(
            "{prose} Single digit values 1, 2 and 3 are present in the baseline sentence. New values 81.1 and 82.2 were recovered."
        );
        assert!(!formula_loss_rescue_acceptable(&baseline, &too_few_new, 0));
    }

    #[test]
    fn formula_loss_small_denominator_still_rejects_length_and_loop_guards() {
        let baseline_numbers = nums(&["10.1", "11.2", "12.3", "13.4", "14.5", "15.6"]);
        let new_numbers = nums(&["81.1", "82.2", "83.3", "84.4"]);
        let (baseline, candidate) =
            formula_small_denominator_case(&baseline_numbers, 5, &new_numbers);

        let filler = (0..180)
            .map(|index| format!("filler{index}"))
            .collect::<Vec<_>>()
            .join(" ");
        let huge = format!("{candidate} {filler}");
        assert!(!formula_loss_rescue_acceptable(&baseline, &huge, 0));

        let repeated_line = format!(
            "{candidate}\nIntro line.\nDie Formel gilt immer wieder.\nDie Formel gilt immer wieder.\nDie Formel gilt immer wieder.\nDie Formel gilt immer wieder.\nDie Formel gilt immer wieder.\nClosing line."
        );
        assert!(!formula_loss_rescue_acceptable(
            &baseline,
            &repeated_line,
            0
        ));

        let repeated_six_gram =
            format!("{candidate} {}", "Die Formel gilt immer wieder. ".repeat(8));
        assert!(!formula_loss_rescue_acceptable(
            &baseline,
            &repeated_six_gram,
            0
        ));
    }

    #[test]
    fn formula_loss_small_denominator_rejects_near_identical_digit_drift() {
        let baseline_numbers = nums(&["10.1", "11.2", "12.3", "13.4", "14.5", "15.6"]);
        let drift_and_new = nums(&["15.7", "81.1", "82.2", "83.3", "84.4"]);
        let (baseline, candidate) =
            formula_small_denominator_case(&baseline_numbers, 5, &drift_and_new);
        assert!(!formula_loss_rescue_acceptable(&baseline, &candidate, 0));
    }

    #[test]
    fn persisted_rescue_strips_duplicated_running_edges() {
        let header = "Kapitel 13 Grenzwertsätze und Folgen 2026";
        let candidate = format!("{header}\nBody text about limits.\nMore body text.\n{header}");
        let cleaned = strip_running_header_footer_duplicates(&candidate);
        assert_eq!(cleaned, "Body text about limits.\nMore body text.");
        let clean = "Body text about limits.\nMore body text.\nFinal line.";
        assert_eq!(strip_running_header_footer_duplicates(clean), clean);
    }

    #[test]
    fn page_signature_tracks_new_ocr_and_formula_fields() {
        let dir = tempfile::tempdir().unwrap();
        let write = |payload: &str| {
            std::fs::write(dir.path().join("meta.json"), payload).unwrap();
            page_signature(dir.path(), 1).unwrap()
        };
        let first = write(
            r#"{"page_labels":[{"page":1,"chars":900,"ocr":true,"ocr_confidence_mean":0.96,"formula_loss":false}]}"#,
        );
        let second = write(
            r#"{"page_labels":[{"page":1,"chars":900,"ocr":true,"ocr_confidence_mean":0.91,"formula_loss":false}]}"#,
        );
        let third = write(
            r#"{"page_labels":[{"page":1,"chars":900,"ocr":true,"ocr_confidence_mean":0.91,"formula_loss":true}]}"#,
        );
        assert_ne!(first, second);
        assert_ne!(second, third);
    }
}
