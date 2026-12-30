//! Vision-model text rescue for pages whose OCR failed.
//!
//! The model is asked to transcribe only visible text. Output is quality-gated
//! before it reaches `rescue.json`; chunking then substitutes it for the failed
//! OCR blocks on the same page.

use lore_core::{
    Book, RescuePage, Result, Store, Vault, read_rescues, upsert_rescue, write_rescues,
};
use lore_infer::ImageSampling;
use std::time::{Duration, Instant};

use crate::enrich::ModelClient;

const RESCUE_BUDGET: Duration = Duration::from_secs(90);
const RESCUE_ATTEMPT1_TIMEOUT: Duration = Duration::from_secs(45);
const RESCUE_ATTEMPT2_TIMEOUT: Duration = Duration::from_secs(30);
const RESCUE_MAX_TOKENS: u32 = 3072;
const RESCUE_CROP_MAX_TOKENS: u32 = 1024;

#[derive(Debug, Clone, Default)]
pub struct RescueOutcome {
    pub candidates: usize,
    pub written: usize,
    pub skipped: usize,
    /// Pages whose candidate text was rejected by a quality or non-regression
    /// gate, so a caller can retry them with a stronger fallback model.
    pub rejected: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
pub fn rescue_book<C: ModelClient + ?Sized>(
    client: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model: &str,
    threshold: f64,
    force: bool,
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<RescueOutcome> {
    rescue_book_pages(
        client, vault, store, book, model, threshold, force, None, progress,
    )
}

/// Same as [`rescue_book`], but `pages` overrides the low-confidence candidate
/// list. This is the single-page repair path used by the Book reader and
/// `lore rescue --page`.
#[allow(clippy::too_many_arguments)]
pub fn rescue_book_pages<C: ModelClient + ?Sized>(
    client: &C,
    vault: &Vault,
    store: &Store,
    book: &Book,
    model: &str,
    threshold: f64,
    force: bool,
    pages: Option<&[u32]>,
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<RescueOutcome> {
    rescue_book_pages_with_options(
        client, vault, store, book, model, threshold, force, pages, true, progress,
    )
}

/// Like [`rescue_book_pages`], with explicit control over born-digital
/// `formula_loss` candidates. Formula-loss rescue passed the sealed-holdout
/// gate and is included by default; pass `false` to exclude those pages.
#[allow(clippy::too_many_arguments)]
pub fn rescue_book_pages_with_options<C: ModelClient + ?Sized>(
    client: &C,
    vault: &Vault,
    _store: &Store,
    book: &Book,
    model: &str,
    threshold: f64,
    force: bool,
    pages: Option<&[u32]>,
    include_formula_loss: bool,
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<RescueOutcome> {
    let _guard = vault.lock_material_write(&book.slug)?;
    let dir = vault.book_dir(&book.slug);
    let report =
        lore_core::rescue_candidate_report_with_options(&dir, threshold, include_formula_loss)?;
    let reasons_by_page: std::collections::HashMap<u32, Vec<String>> = report
        .iter()
        .map(|candidate| (candidate.page, candidate.reasons.clone()))
        .collect();
    let candidates = match pages {
        Some(pages) => {
            let mut pages = pages.to_vec();
            pages.sort_unstable();
            pages.dedup();
            pages
        }
        None => reasons_by_page.keys().copied().collect(),
    };
    if candidates.is_empty() {
        return Ok(RescueOutcome::default());
    }

    let mut records = read_rescues(&dir)?;
    // Parse page signatures and optional glare ROIs once for the whole rescue.
    let signatures = lore_core::rescue_page_signatures(&dir);
    let glare_bboxes = lore_core::read_scanner_glare_bboxes(&dir);
    let existing_ocr = read_existing_page_texts(&dir);
    let page_context = read_rescue_page_context(&dir);
    let (hyphenation_vocab, hyphenated_tokens) = lore_core::textfix::collect_hyphenation_vocabulary(
        &existing_ocr
            .values()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let mut outcome = RescueOutcome {
        candidates: candidates.len(),
        ..Default::default()
    };

    for (index, page) in candidates.iter().enumerate() {
        progress(index, candidates.len(), &format!("rescuing page {page}"));
        let image_path = dir.join("pages").join(format!("page-{page:04}.png"));
        if !image_path.is_file() {
            progress(
                index,
                candidates.len(),
                &format!("page {page}: no page image"),
            );
            outcome.skipped += 1;
            continue;
        }
        if !force
            && let Some(existing) = records
                .iter()
                .find(|record| record.page == *page && !record.text.trim().is_empty())
        {
            // Human-reviewed transcriptions are never replaced automatically.
            if existing.reviewed {
                progress(
                    index,
                    candidates.len(),
                    &format!("page {page}: reviewed rescue kept"),
                );
                outcome.skipped += 1;
                continue;
            }
            // A fresh rescue already covers the current extraction. A stale
            // signed rescue does not block a replacement, because indexing
            // ignores it and the page would otherwise stay unrescued.
            if lore_core::rescue_is_current(existing, &signatures) {
                progress(
                    index,
                    candidates.len(),
                    &format!("page {page}: already rescued"),
                );
                outcome.skipped += 1;
                continue;
            }
        }
        let bytes = std::fs::read(&image_path)?;
        // When Textbook Scanner exported a localized glare ROI for this page
        // and baseline OCR exists, try targeted patch rescue first so clean
        // paragraphs outside the glare spot are never altered.
        let mut text = String::new();
        let page_started = Instant::now();
        if let Some(&bbox) = glare_bboxes.get(page)
            && let Some(baseline) = existing_ocr.get(page)
            && !baseline.trim().is_empty()
            && let Some(crop_png) = lore_core::crop_png_norm(&bytes, bbox, 0.04)
            && let Ok(Some(patch_text)) = rescue_region_crop(client, &crop_png, baseline, model)
        {
            text = patch_text;
        }
        if text.is_empty() {
            let prompt = rescue_prompt_for(model, book, *page);
            let budget = RESCUE_BUDGET.saturating_sub(page_started.elapsed());
            if budget.is_zero() {
                progress(
                    index,
                    candidates.len(),
                    &format!("page {page}: rescue budget exhausted before transcription"),
                );
                outcome.skipped += 1;
                outcome.rejected.push(*page);
                continue;
            }
            match transcribe_page(client, &bytes, &prompt, budget) {
                Ok(clean) => text = clean,
                Err(error) => {
                    // A truncated or looping page must not abort the whole
                    // rescue run; mark this page for a later retry/manual review.
                    progress(index, candidates.len(), &format!("page {page}: {error}"));
                    outcome.skipped += 1;
                    outcome.rejected.push(*page);
                    continue;
                }
            }
        }
        text = lore_core::textfix::dehyphenate_linebreaks(
            &text,
            &hyphenation_vocab,
            &hyphenated_tokens,
        );
        text = lore_core::strip_running_header_footer_duplicates(&text);
        if !rescue_text_ok(&text) {
            if std::env::var("LORE_RESCUE_DEBUG").is_ok() {
                eprintln!("page {page} raw rescue output: {text:?}");
            }
            progress(
                index,
                candidates.len(),
                &format!("page {page}: skipped by quality gate"),
            );
            outcome.skipped += 1;
            outcome.rejected.push(*page);
            continue;
        }
        if expects_latin_script(&book.language) && has_script_drift(&text) {
            progress(
                index,
                candidates.len(),
                &format!("page {page}: skipped by hallucination guard (script drift)"),
            );
            outcome.skipped += 1;
            outcome.rejected.push(*page);
            continue;
        }
        if !force && let Some(baseline) = existing_ocr.get(page) {
            let reasons = reasons_by_page.get(page).map(Vec::as_slice).unwrap_or(&[]);
            let (empty_formula_items, baseline_is_ocr) =
                page_context.get(page).copied().unwrap_or((0, false));
            if !lore_core::should_accept_page_rescue_with_context(
                baseline,
                &text,
                reasons,
                empty_formula_items,
                baseline_is_ocr,
            ) {
                progress(
                    index,
                    candidates.len(),
                    &format!("page {page}: kept baseline OCR (scored higher than rescue)"),
                );
                outcome.skipped += 1;
                outcome.rejected.push(*page);
                continue;
            }
        }
        upsert_rescue(
            &mut records,
            RescuePage {
                page: *page,
                text,
                model: model.to_string(),
                ai_generated: true,
                reviewed: false,
                created_at: lore_core::model::now(),
                page_signature: signatures.get(page).cloned(),
            },
        );
        write_rescues(&dir, &records)?;
        outcome.written += 1;
    }
    progress(candidates.len(), candidates.len(), "rescue complete");
    Ok(outcome)
}

/// Opt-in Stage 2 cropped-region VLM OCR recovery (keeps RapidOCR/Docling as
/// the fast Stage 1 default). Sends a single PNG crop to the configured OCR VLM
/// (`"OCR:"` for PaddleOCR-VL) and returns `Some(text)` only when the output
/// passes both quality gating and the non-regression score comparison against
/// the baseline RapidOCR block text.
pub fn rescue_region_crop<C: ModelClient + ?Sized>(
    client: &C,
    crop_png: &[u8],
    baseline_text: &str,
    model: &str,
) -> Result<Option<String>> {
    let prompt = if model.to_lowercase().contains("paddleocr") {
        "OCR:".to_string()
    } else {
        "Transcribe only the clearly visible text in reading order. Plain text only.".to_string()
    };
    let sampling = ImageSampling::deterministic(768, Duration::from_secs(60));
    let raw = client.describe_image_sampling(crop_png, "image/png", &prompt, &sampling)?;
    let cleaned = clean_rescue(&raw);
    if !rescue_text_ok_with_limits(&cleaned, 3, 1) {
        return Ok(None);
    }
    if !lore_core::should_accept_rescue(baseline_text, &cleaned) {
        return Ok(None);
    }
    Ok(Some(cleaned))
}

/// Hardened DRY settings used after a loop abort or truncation. The sentinel
/// sequence breaker replaces DRY's default newline/punctuation breakers because
/// VLM loops often consist of exactly those characters.
fn hardened_sampling(
    temperature: f32,
    top_p: f32,
    max_tokens: u32,
    timeout: Duration,
) -> ImageSampling {
    ImageSampling {
        max_tokens,
        temperature,
        top_p: Some(top_p),
        repeat_penalty: Some(1.0),
        dry_multiplier: Some(0.8),
        dry_base: Some(1.75),
        dry_allowed_length: Some(4),
        dry_penalty_last_n: Some(512),
        dry_sequence_breakers: vec!["␞".to_string()],
        timeout,
    }
}

fn transcribe_page<C: ModelClient + ?Sized>(
    client: &C,
    image: &[u8],
    prompt: &str,
    budget: Duration,
) -> std::result::Result<String, String> {
    let started = Instant::now();
    let mut failures = Vec::new();
    let remaining = || budget.saturating_sub(started.elapsed());

    // Attempt 1: deterministic full page.
    if !remaining().is_zero() {
        let timeout = remaining().min(RESCUE_ATTEMPT1_TIMEOUT);
        let sampling = ImageSampling::deterministic(RESCUE_MAX_TOKENS, timeout);
        match client.describe_image_sampling(image, "image/png", prompt, &sampling) {
            Ok(raw) => {
                let cleaned = clean_rescue(&raw);
                if rescue_text_ok(&cleaned) {
                    return Ok(cleaned);
                }
                failures.push("attempt 1 rejected by quality gate".to_string());
            }
            Err(error) => failures.push(format!("attempt 1: {error}")),
        }
    } else {
        failures.push("attempt 1: budget exhausted".to_string());
    }

    // Attempt 2: minimal entropy + hardened DRY on the full page.
    if !remaining().is_zero() {
        let timeout = remaining().min(RESCUE_ATTEMPT2_TIMEOUT);
        let sampling = hardened_sampling(0.15, 0.90, RESCUE_MAX_TOKENS, timeout);
        match client.describe_image_sampling(image, "image/png", prompt, &sampling) {
            Ok(raw) => {
                let cleaned = clean_rescue(&raw);
                if rescue_text_ok(&cleaned) {
                    return Ok(cleaned);
                }
                failures.push("attempt 2 rejected by quality gate".to_string());
            }
            Err(error) => failures.push(format!("attempt 2: {error}")),
        }
    } else {
        failures.push("attempt 2: budget exhausted".to_string());
    }

    // Attempt 3: split the page into two overlapping horizontal halves.
    let mut halves = Vec::new();
    let upper = lore_core::crop_png_norm(image, [0.0, 0.0, 1.0, 0.55], 0.0);
    let lower = lore_core::crop_png_norm(image, [0.0, 0.45, 1.0, 1.0], 0.0);
    match (upper, lower) {
        (Some(upper), Some(lower)) => {
            let per_half = remaining() / 2;
            for (label, crop) in [("upper", upper), ("lower", lower)] {
                if per_half.is_zero() || remaining().is_zero() {
                    failures.push(format!("attempt 3 {label} half: budget exhausted"));
                    halves.clear();
                    break;
                }
                let timeout = remaining().min(per_half);
                let sampling = hardened_sampling(0.25, 0.95, RESCUE_CROP_MAX_TOKENS, timeout);
                match client.describe_image_sampling(&crop, "image/png", prompt, &sampling) {
                    Ok(raw) => {
                        let cleaned = clean_rescue(&raw);
                        if rescue_text_ok_with_limits(&cleaned, 3, 1) {
                            halves.push(cleaned);
                        } else {
                            failures
                                .push(format!("attempt 3 {label} half rejected by quality gate"));
                            halves.clear();
                            break;
                        }
                    }
                    Err(error) => {
                        failures.push(format!("attempt 3 {label} half: {error}"));
                        halves.clear();
                        break;
                    }
                }
            }
            if halves.len() == 2 {
                let combined = halves.join("\n\n");
                if rescue_text_ok(&combined) {
                    return Ok(combined);
                }
                failures.push("attempt 3 combined halves rejected by quality gate".to_string());
            }
        }
        _ => failures.push("attempt 3: could not split page into halves".to_string()),
    }

    Err(format!(
        "rescue failed after retry ladder: {}",
        failures.join("; ")
    ))
}

fn expects_latin_script(language: &str) -> bool {
    let language = language.to_lowercase();
    language.starts_with("de") || language.starts_with("en")
}

fn has_script_drift(text: &str) -> bool {
    let total = text.chars().filter(|ch| !ch.is_whitespace()).count();
    if total == 0 {
        return false;
    }
    let drift = text
        .chars()
        .filter(|ch| {
            matches!(
                *ch as u32,
                0x0400..=0x04FF | 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF
            )
        })
        .count();
    // >2% of non-whitespace characters in unexpected scripts is a hallucination
    // or wrong-language decode for a German/English book.
    drift > 0 && drift * 50 > total
}

fn read_existing_page_texts(book_dir: &std::path::Path) -> std::collections::HashMap<u32, String> {
    let mut out = std::collections::HashMap::new();
    let path = book_dir.join("blocks.jsonl");
    let Ok(pages) = lore_core::read_blocks(&path) else {
        return out;
    };
    for page in pages {
        let text = page
            .blocks
            .iter()
            .map(|b| b.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            out.insert(page.page, text);
        }
    }
    out
}

fn read_rescue_page_context(
    book_dir: &std::path::Path,
) -> std::collections::HashMap<u32, (usize, bool)> {
    let mut out = std::collections::HashMap::new();
    let Ok(text) = std::fs::read_to_string(book_dir.join("meta.json")) else {
        return out;
    };
    let Ok(meta) = serde_json::from_str::<serde_json::Value>(lore_core::fsutil::strip_bom(&text))
    else {
        return out;
    };
    let Some(labels) = meta
        .get("page_labels")
        .and_then(serde_json::Value::as_array)
    else {
        return out;
    };
    for label in labels {
        let Some(page) = label.get("page").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let empty = label
            .get("docling_empty_formula_items")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let is_ocr = label
            .get("ocr")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        out.insert(page as u32, (empty, is_ocr));
    }
    out
}

fn rescue_prompt_for(model: &str, book: &Book, page: u32) -> String {
    // Dedicated OCR VLMs like PaddleOCR-VL expect short task-prefix prompts;
    // general instruction-tuned VLMs take the full transcription instruction.
    if model.to_lowercase().contains("paddleocr") {
        "OCR:".to_string()
    } else {
        rescue_prompt(book, page)
    }
}

fn rescue_prompt(book: &Book, page: u32) -> String {
    format!(
        "You are transcribing a scanned textbook page for a searchable archive.\n\
         Book: {}\nPage: {page}\n\
         Transcribe only text that is clearly visible, in natural reading order. \
         Include headings, subheadings, captions, map and table labels, dates, \
         exercise numbers and source citations. Do not describe pictures. Do not \
         guess or complete missing words. If a region is illegible, skip it. \
         Output clean text with no commentary or code fences; use Markdown \
         headings (`#`, `##`) for clear headings and Markdown pipe tables \
         (`| col | col |`) for tables when present.",
        book.title
    )
}

fn clean_rescue(text: &str) -> String {
    let text = text.replace("<|end_of_sentence|>", "");
    let text = text.trim();
    let text = if let Some(rest) = text.strip_prefix("```") {
        match rest.split_once('\n') {
            // A multi-line fenced block may carry a language tag on the
            // opening fence line; drop that whole line, not just the backticks.
            Some((_, body)) => body.strip_suffix("```").unwrap_or(body).trim(),
            None => rest.strip_suffix("```").unwrap_or(rest).trim(),
        }
    } else {
        text
    };
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank <= 1 {
                out.push('\n');
            }
            continue;
        }
        let line = lore_core::clean_rescue_markdown(line);
        if line.trim().is_empty() {
            continue;
        }
        blank = 0;
        out.push_str(&line);
        out.push('\n');
    }
    out.trim().to_string()
}

fn rescue_text_ok(text: &str) -> bool {
    rescue_text_ok_with_limits(text, 12, 3)
}

fn rescue_text_ok_with_limits(text: &str, min_chars: usize, min_words: usize) -> bool {
    let chars = text.chars().count();
    if !(min_chars..=20_000).contains(&chars) {
        return false;
    }
    let lower = text.to_lowercase();
    if [
        "i cannot",
        "i can't",
        "i'm sorry",
        "as an ai",
        "unable to transcribe",
        "no readable text",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
    {
        return false;
    }
    let trimmed = lower.trim_start();
    if [
        "here is",
        "here's",
        "the image",
        "this image",
        "auf dieser seite",
        "das bild zeigt",
        "ich kann",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
    {
        return false;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < min_words {
        return false;
    }
    let one_letter = words
        .iter()
        .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() == 1)
        .count();
    let symbolic_math = text.chars().any(|ch| "=+×÷<>".contains(ch));
    if one_letter * 10 > words.len() * 4 && !symbolic_math {
        return false;
    }
    let alnum = text.chars().filter(|ch| ch.is_alphanumeric()).count();
    let math = text
        .chars()
        .filter(|ch| "=+×÷<>^_()[]{}∑∫√±≤≥∞→∂∆".contains(*ch))
        .count();
    let min_alnum_ratio = if math * 20 >= chars { 0.20 } else { 0.35 };
    if (alnum as f32) / (chars as f32) < min_alnum_ratio {
        return false;
    }
    let mut previous = "";
    let mut repeats = 0;
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line == previous {
            repeats += 1;
            if repeats >= 5 {
                return false;
            }
        } else {
            repeats = 0;
            previous = line;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        text: String,
    }

    impl ModelClient for Fake {
        fn describe_image(
            &self,
            _image: &[u8],
            _mime: &str,
            _prompt: &str,
            _max_tokens: u32,
        ) -> Result<String> {
            Ok(self.text.clone())
        }

        fn chat(&self, _prompt: &str, _max_tokens: u32) -> Result<String> {
            Ok(String::new())
        }
    }

    struct RetryFake {
        calls: std::cell::RefCell<Vec<ImageSampling>>,
        responses:
            std::cell::RefCell<std::collections::VecDeque<std::result::Result<String, String>>>,
    }

    impl ModelClient for RetryFake {
        fn describe_image(
            &self,
            _image: &[u8],
            _mime: &str,
            _prompt: &str,
            _max_tokens: u32,
        ) -> Result<String> {
            Ok(String::new())
        }

        fn chat(&self, _prompt: &str, _max_tokens: u32) -> Result<String> {
            Ok(String::new())
        }

        fn describe_image_sampling(
            &self,
            _image: &[u8],
            _mime: &str,
            _prompt: &str,
            sampling: &ImageSampling,
        ) -> Result<String> {
            self.calls.borrow_mut().push(sampling.clone());
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err("no scripted response".into()))
                .map_err(lore_core::CoreError::msg)
        }
    }

    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x20, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfc,
        0x18, 0xed, 0xa3, 0x00, 0x00, 0x00, 0x37, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0xed, 0xd1,
        0xc1, 0x0d, 0x00, 0x30, 0x08, 0xc3, 0xc0, 0x94, 0xfd, 0x77, 0x4e, 0x47, 0x30, 0x1f, 0x7e,
        0xbe, 0x01, 0x82, 0x64, 0x5e, 0xdb, 0x5c, 0x9a, 0xd3, 0xf5, 0x78, 0x60, 0xc1, 0x1f, 0x20,
        0x13, 0x21, 0x13, 0x21, 0x13, 0x21, 0x13, 0x21, 0x13, 0x21, 0x13, 0x21, 0x13, 0x21, 0x13,
        0x85, 0x7c, 0xc7, 0xf1, 0x03, 0x3d, 0x38, 0xc3, 0x3a, 0x7c, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn rescue_retries_with_hardened_dry_after_loop_abort() {
        let fake = RetryFake {
            calls: Default::default(),
            responses: std::cell::RefCell::new(std::collections::VecDeque::from([
                Err("streaming loop aborted: repeated tail".to_string()),
                Ok("Die Potsdamer Konferenz\n1945 trafen sich Truman, Churchill und Stalin in Potsdam.".to_string()),
            ])),
        };
        let text = transcribe_page(&fake, b"not-a-png", "prompt", Duration::from_secs(90))
            .expect("second attempt should succeed");
        assert!(text.contains("Potsdamer"));
        let calls = fake.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].temperature, 0.0);
        assert_eq!(calls[0].timeout, RESCUE_ATTEMPT1_TIMEOUT);
        assert_eq!(calls[1].temperature, 0.15);
        assert_eq!(calls[1].timeout, RESCUE_ATTEMPT2_TIMEOUT);
        assert_eq!(calls[1].top_p, Some(0.90));
        assert_eq!(calls[1].dry_multiplier, Some(0.8));
        assert_eq!(calls[1].dry_base, Some(1.75));
        assert_eq!(calls[1].dry_allowed_length, Some(4));
        assert_eq!(calls[1].dry_penalty_last_n, Some(512));
        assert_eq!(calls[1].dry_sequence_breakers, vec!["␞".to_string()]);
    }

    #[test]
    fn rescue_splits_page_after_two_truncations() {
        let fake = RetryFake {
            calls: Default::default(),
            responses: std::cell::RefCell::new(std::collections::VecDeque::from([
                Err(
                    "model response was truncated at max_tokens (finish_reason=length)".to_string(),
                ),
                Err(
                    "model response was truncated at max_tokens (finish_reason=length)".to_string(),
                ),
                Ok("Oberer Abschnitt mit einer vollständigen Teilseite.".to_string()),
                Ok("Unterer Abschnitt mit einer zweiten Teilseite.".to_string()),
            ])),
        };
        let text = transcribe_page(&fake, TINY_PNG, "prompt", Duration::from_secs(90))
            .expect("third split attempt should succeed");
        assert!(text.contains("Oberer Abschnitt"));
        assert!(text.contains("Unterer Abschnitt"));
        let calls = fake.calls.borrow();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[2].temperature, 0.25);
        assert_eq!(calls[2].top_p, Some(0.95));
        assert_eq!(calls[2].max_tokens, RESCUE_CROP_MAX_TOKENS);
    }

    #[test]
    fn hallucination_guard_rejects_chatter_and_script_drift() {
        assert!(expects_latin_script("de"));
        assert!(expects_latin_script("en-US"));
        assert!(!expects_latin_script("uk"));
        assert!(has_script_drift("Это совершенно другой текст"));
        assert!(!has_script_drift("Die Mauer 1961"));
        assert!(!rescue_text_ok(
            "Here is the transcription of the page: Die Mauer 1961."
        ));
    }

    #[test]
    fn budget_exhaustion_skips_all_attempts() {
        let fake = RetryFake {
            calls: Default::default(),
            responses: Default::default(),
        };
        let error = transcribe_page(&fake, TINY_PNG, "prompt", Duration::ZERO).unwrap_err();
        assert!(error.contains("budget exhausted"), "{error}");
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn quality_gate_keeps_dense_formula_pages() {
        assert!(rescue_text_ok(
            "x = (b ± √(b² - 4ac)) / 2a\n∑∞k=1 ak = limn→∞ (Sn) = S"
        ));
        assert!(!rescue_text_ok("||| >>> === --- *** ||| >>> === ---"));
    }

    #[test]
    fn quality_gate_rejects_refusals_and_repeats() {
        assert!(!rescue_text_ok(
            "I cannot transcribe this image because it is unclear."
        ));
        assert!(!rescue_text_ok(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        ));
        assert!(!rescue_text_ok(&"same line\n".repeat(8)));
        assert!(rescue_text_ok(
            "Die Potsdamer Konferenz\n1945 trafen sich Truman, Churchill und Stalin in Potsdam."
        ));
        assert!(rescue_text_ok("3. USA und Europa"));
        assert!(rescue_text_ok("1. Die Mauer – Ein Symbol der Teilung"));
        assert!(rescue_text_ok(
            "1. 2x + 3 = 7\n2. 4y - 5 = 11\n3. x = 2, y = 4, z = 6\n4. 1989 + 1990 - 2001"
        ));
        assert!(!rescue_text_ok("||| >>> === --- *** ||| >>> === ---"));
    }

    #[test]
    fn clean_rescue_strips_fence_and_language_tag() {
        assert_eq!(clean_rescue("Text body<|end_of_sentence|>\n"), "Text body");
        assert_eq!(
            clean_rescue("```text\nDie Mauer\n1949 gegründet.\n```"),
            "Die Mauer\n1949 gegründet."
        );
        assert_eq!(clean_rescue("```markdown\nTitel\n```"), "Titel");
        assert_eq!(clean_rescue("```\nPlain text body\n```"), "Plain text body");
        assert_eq!(clean_rescue("```text\r\nZeile\r\n```"), "Zeile");
        assert_eq!(
            clean_rescue("Kein Zaun\nZeile zwei"),
            "Kein Zaun\nZeile zwei"
        );
        assert_eq!(
            clean_rescue("## Titel\n\n**Q1** Text\n\n---\n\nMehr"),
            "## Titel\n\nQ1 Text\n\nMehr"
        );
        assert_eq!(
            clean_rescue("| Jahr | Ereignis |\n| --- | --- |\n| 1961 | Mauerbau |"),
            "| Jahr | Ereignis |\n| --- | --- |\n| 1961 | Mauerbau |"
        );
    }

    #[test]
    fn rescue_writes_quality_checked_text_and_skips_on_second_run() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "buch",
            "Geschichte 9",
            None,
            "Geschichte",
            Some(9),
            "de",
            "sha",
        );
        let id = store.upsert_book(&book).unwrap();
        let book = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(book_dir.join("pages")).unwrap();
        std::fs::write(book_dir.join("pages/page-0008.png"), b"png").unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":8,"ocr_confidence":20.0,"chars":10}]}"#,
        )
        .unwrap();

        let fake = Fake {
            text:
                "Die Potsdamer Konferenz\n1945 trafen sich Truman, Churchill und Stalin in Potsdam."
                    .into(),
        };
        let mut progress = |_: usize, _: usize, _: &str| {};
        let outcome = rescue_book(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(outcome.written, 1);
        let records = read_rescues(&book_dir).unwrap();
        assert_eq!(records[0].page, 8);
        assert!(records[0].text.contains("Potsdamer"));
        assert!(records[0].ai_generated);

        let again = rescue_book(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(again.written, 0);
        assert_eq!(again.skipped, 1);

        // An explicit page overrides the low-confidence candidate filter.
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":8,"ocr_confidence":99.0,"chars":900}]}"#,
        )
        .unwrap();
        let explicit = rescue_book_pages(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            true,
            Some(&[8]),
            &mut progress,
        )
        .unwrap();
        assert_eq!(explicit.candidates, 1);
        assert_eq!(explicit.written, 1);
    }

    #[test]
    fn rescue_book_pages_includes_formula_loss_by_default_with_opt_out() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "formeln",
            "Mathematik 10",
            None,
            "Mathematik",
            Some(10),
            "de",
            "sha-formeln",
        );
        let id = store.upsert_book(&book).unwrap();
        let book = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(book_dir.join("pages")).unwrap();
        std::fs::write(book_dir.join("pages/page-0001.png"), b"png").unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":900,"needs_ocr":false,"ocr":false,"ocr_confidence":95.0,"formula_loss":true}]}"#,
        )
        .unwrap();
        let fake = Fake {
            text: "x = (b ± √(b² - 4ac)) / 2a\n∑∞k=1 ak = limn→∞ (Sn) = S".into(),
        };
        let mut progress = |_: usize, _: usize, _: &str| {};

        let outcome = rescue_book_pages(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            None,
            &mut progress,
        )
        .unwrap();
        assert_eq!(outcome.candidates, 1);
        assert_eq!(outcome.written, 1);

        let excluded = rescue_book_pages_with_options(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            None,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(excluded.candidates, 0);
        assert_eq!(excluded.written, 0);
    }

    #[test]
    fn rescue_joins_line_wrapped_words_using_clean_book_vocabulary() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "dehyphen",
            "Geschichte 9",
            None,
            "Geschichte",
            Some(9),
            "de",
            "sha-dehyphen",
        );
        let id = store.upsert_book(&book).unwrap();
        let book = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(book_dir.join("pages")).unwrap();
        std::fs::write(book_dir.join("pages/page-0002.png"), b"png").unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":2,"ocr_confidence":20.0,"chars":10}]}"#,
        )
        .unwrap();
        let clean_block = serde_json::json!({
            "block_id": "b1",
            "page": 1,
            "type": "text",
            "text": "Die Entwicklung und die Wiedervereinigung praegten die Regierung. Der Ost-West-Konflikt blieb bestehen. Die sugar-free Diaet war neu."
        });
        std::fs::write(book_dir.join("blocks.jsonl"), format!("{clean_block}\n")).unwrap();
        let fake = Fake {
            text: "Die Entwick-\nlung und die Wieder-\nvereinigung praegten die Regierung. Der Ost-West-\nKonflikt blieb bestehen. Die sugar-\nfree Diaet war neu."
                .into(),
        };
        let mut progress = |_: usize, _: usize, _: &str| {};
        let outcome = rescue_book(
            &fake,
            &vault,
            &store,
            &book,
            "fake-vlm",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(outcome.written, 1);
        let records = read_rescues(&book_dir).unwrap();
        let text = &records[0].text;
        assert!(text.contains("Entwicklung"), "{text}");
        assert!(text.contains("Wiedervereinigung"), "{text}");
        assert!(text.contains("Ost-West-Konflikt"), "{text}");
        assert!(text.contains("sugar-free"), "{text}");
    }

    #[test]
    fn rescue_prompt_adapts_for_paddleocr_models() {
        let book = Book::new("b", "History 9", None, "History", Some(9), "de", "sha");
        assert_eq!(rescue_prompt_for("paddleocr-vl-1.6-q8", &book, 4), "OCR:");
        assert_eq!(rescue_prompt_for("paddleocr-vl-1.8-bf16", &book, 4), "OCR:");
        assert!(rescue_prompt_for("qwen3vl-8b-instruct-q4", &book, 4).contains("transcribing"));
    }

    #[test]
    fn stale_rescue_is_regenerated_and_reviewed_rescues_are_protected() {
        use lore_core::chunk::{Block, PageDoc};

        struct CountingFake {
            text: &'static str,
            calls: std::cell::Cell<usize>,
        }

        impl ModelClient for CountingFake {
            fn describe_image(
                &self,
                _image: &[u8],
                _mime: &str,
                _prompt: &str,
                _max_tokens: u32,
            ) -> Result<String> {
                self.calls.set(self.calls.get() + 1);
                Ok(self.text.to_string())
            }

            fn chat(&self, _prompt: &str, _max_tokens: u32) -> Result<String> {
                Ok(String::new())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "buch",
            "Geschichte 9",
            None,
            "Geschichte",
            Some(9),
            "de",
            "sha",
        );
        let id = store.upsert_book(&book).unwrap();
        let book = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(book_dir.join("pages")).unwrap();
        std::fs::write(book_dir.join("pages/page-0008.png"), b"png").unwrap();
        let meta = |confidence: f64| {
            format!(
                r#"{{"page_labels":[{{"page":8,"ocr_confidence":{confidence},"chars":10,"needs_ocr":true,"ocr":true}}]}}"#
            )
        };
        std::fs::write(book_dir.join("meta.json"), meta(20.0)).unwrap();

        let first_fake = CountingFake {
            text: "Erste Fassung der Potsdamer Konferenz 1945 in Potsdam.",
            calls: Default::default(),
        };
        let mut progress = |_: usize, _: usize, _: &str| {};
        let first = rescue_book(
            &first_fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(first.written, 1);
        assert_eq!(first_fake.calls.get(), 1);
        let first_record = read_rescues(&book_dir).unwrap().remove(0);
        assert!(first_record.page_signature.is_some());

        // Unchanged page: fresh rescue costs zero inference calls.
        let same = rescue_book(
            &first_fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(same.written, 0);
        assert_eq!(same.skipped, 1);
        assert_eq!(first_fake.calls.get(), 1);

        // OCR confidence 20 -> 30 changes the signature. The old signed rescue
        // is stale (not indexed) and must not block a replacement.
        std::fs::write(book_dir.join("meta.json"), meta(30.0)).unwrap();
        let page = || {
            vec![PageDoc {
                page: 8,
                printed_page: None,
                ocr: true,
                width: 100.0,
                height: 100.0,
                blocks: vec![Block {
                    block_id: Some("b1".into()),
                    text: "garbled old OCR".into(),
                    size: 10.0,
                    bold: false,
                    heading: false,
                    level: 0,
                    is_table: false,
                }],
            }]
        };
        let mut stale_pages = page();
        assert!(!lore_core::apply_rescued_pages(&book_dir, &mut stale_pages));

        let second_fake = CountingFake {
            text: "Zweite Fassung der Potsdamer Konferenz 1945 in Potsdam.",
            calls: Default::default(),
        };
        let replaced = rescue_book(
            &second_fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(replaced.written, 1);
        assert_eq!(second_fake.calls.get(), 1);
        let record = read_rescues(&book_dir).unwrap().remove(0);
        assert_ne!(record.text, first_record.text);
        assert_ne!(record.page_signature, first_record.page_signature);
        let mut fresh_pages = page();
        assert!(lore_core::apply_rescued_pages(&book_dir, &mut fresh_pages));
        assert!(fresh_pages[0].blocks[0].text.contains("Zweite Fassung"));

        // Human-reviewed records are never replaced automatically...
        let mut reviewed = read_rescues(&book_dir).unwrap();
        reviewed[0].reviewed = true;
        lore_core::write_rescues(&book_dir, &reviewed).unwrap();
        std::fs::write(book_dir.join("meta.json"), meta(40.0)).unwrap();
        let third_fake = CountingFake {
            text: "Dritte Fassung der Potsdamer Konferenz 1945 in Potsdam.",
            calls: Default::default(),
        };
        let protected = rescue_book(
            &third_fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(protected.written, 0);
        assert_eq!(third_fake.calls.get(), 0);

        // ...but an explicit forced rescue may still replace them.
        let forced = rescue_book(
            &third_fake,
            &vault,
            &store,
            &book,
            "fake-vision",
            50.0,
            true,
            &mut progress,
        )
        .unwrap();
        assert_eq!(forced.written, 1);
        assert_eq!(third_fake.calls.get(), 1);
    }

    #[test]
    fn non_forced_rescue_skips_worse_ai_output_against_blocks_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        let book = Book::new(
            "non-regression-test",
            "Non-Regression",
            None,
            "Geschichte",
            Some(9),
            "de",
            "hash-nr",
        );
        let id = store.upsert_book(&book).unwrap();
        let book = store.get_book(id).unwrap().unwrap();
        let book_dir = vault.book_dir(&book.slug);
        std::fs::create_dir_all(book_dir.join("pages")).unwrap();
        std::fs::write(book_dir.join("pages/page-0001.png"), b"png").unwrap();
        std::fs::write(
            book_dir.join("meta.json"),
            r#"{"page_labels":[{"page":1,"chars":260,"needs_ocr":false,"ocr":true,"ocr_confidence":35.0}]}"#,
        )
        .unwrap();
        // Clean baseline OCR stored in one-block-per-line blocks.jsonl format.
        let clean_block = serde_json::json!({
            "block_id": "b1",
            "page": 1,
            "type": "text",
            "text": "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989. Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit. Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven."
        });
        std::fs::write(book_dir.join("blocks.jsonl"), format!("{clean_block}\n")).unwrap();

        let weaker = Fake {
            text: "Die Mauer stand in Berlin im Jahr 1961.".into(),
        };
        let mut progress = |_done: usize, _total: usize, _msg: &str| {};
        let out = rescue_book(
            &weaker,
            &vault,
            &store,
            &book,
            "fake-vlm",
            50.0,
            false,
            &mut progress,
        )
        .unwrap();
        assert_eq!(out.written, 0);
        assert_eq!(out.skipped, 1);
        assert_eq!(out.rejected, vec![1]);
    }

    #[test]
    fn rescue_region_crop_keeps_rapidocr_unless_vlm_improves_it() {
        let clean = "Die Berliner Mauer wurde am 13. August 1961 errichtet und teilte die Stadt bis zum 9. November 1989. Millionen Menschen erlebten die Folgen dieser Teilung im Alltag, in ihren Familien und in ihrer Arbeit. Die Quellen auf dieser Doppelseite zeigen unterschiedliche Perspektiven.";
        let garbage = "| > > > D P > F > D > x x | } { % $";

        let better_vlm = Fake { text: clean.into() };
        assert_eq!(
            rescue_region_crop(&better_vlm, b"png", garbage, "paddleocr-vl-1.6-q8").unwrap(),
            Some(clean.to_string())
        );

        let weaker_vlm = Fake {
            text: "Kurzer Fragmenttext.".into(),
        };
        assert_eq!(
            rescue_region_crop(&weaker_vlm, b"png", clean, "paddleocr-vl-1.6-q8").unwrap(),
            None
        );

        // Short valid crop labels (e.g. "Unit 4", "1945–1949", "Aufgabe 3")
        // pass region-crop minima when replacing worse baseline text.
        for label in ["Unit 4", "1945–1949", "Aufgabe 3"] {
            let label_vlm = Fake { text: label.into() };
            assert_eq!(
                rescue_region_crop(&label_vlm, b"png", "|||", "paddleocr-vl-1.6-q8").unwrap(),
                Some(label.to_string()),
                "{label}"
            );
        }
        // Refusals and punctuation noise are still rejected for short crops.
        assert_eq!(
            rescue_region_crop(
                &Fake { text: "!!!".into() },
                b"png",
                "",
                "paddleocr-vl-1.6-q8"
            )
            .unwrap(),
            None
        );
    }
}
