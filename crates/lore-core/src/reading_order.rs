//! Strictly gated geometric reading-order repair.
//!
//! Only pages whose extraction order jumps back above a vertically overlapping
//! long block in the same column are repaired (the interleaved-column
//! signature). Clean pages are never reordered. The repair is a geometry-only
//! XY-cut that strips a spanning top title, splits clean vertical columns,
//! reads wide body columns before narrow sidebars, and falls back to top-to-
//! bottom order when no split is reliable.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone)]
pub(crate) struct GeoBlock {
    pub(crate) x0: f64,
    pub(crate) y0: f64,
    pub(crate) x1: f64,
    pub(crate) y1: f64,
    pub(crate) text_chars: usize,
    pub(crate) is_table: bool,
}

#[derive(Debug, Deserialize)]
struct RawBlock {
    #[serde(default)]
    page: u32,
    #[serde(default)]
    text: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    bbox: Vec<f64>,
}

fn valid_rect(bbox: &[f64]) -> Option<(f64, f64, f64, f64)> {
    if bbox.len() != 4 || bbox.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let (x0, y0, x1, y1) = (bbox[0], bbox[1], bbox[2], bbox[3]);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// True when the page shows at least one long non-table block read after a
/// long block more than 100pt higher in the same column that still overlaps
/// it vertically. Clean pages and single narrow sidebars never match.
pub(crate) fn needs_repair(blocks: &[GeoBlock]) -> bool {
    if blocks.len() < 4 {
        return false;
    }
    let prose: Vec<&GeoBlock> = blocks
        .iter()
        .filter(|block| !block.is_table && block.text_chars >= 80)
        .collect();
    for (index, a) in prose.iter().enumerate() {
        for b in &prose[index + 1..] {
            let overlap = (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0);
            let min_width = (a.x1 - a.x0).min(b.x1 - b.x0);
            if overlap >= min_width * 0.75 && a.y0 - b.y0 > 100.0 && b.y1 >= a.y0 - 30.0 {
                return true;
            }
        }
    }
    false
}

/// Suspect pages from `blocks.jsonl` (falling back to `source-blocks.jsonl`).
pub(crate) fn suspect_pages(book_dir: &Path) -> HashSet<u32> {
    let Some(path) = [
        book_dir.join("blocks.jsonl"),
        book_dir.join("source-blocks.jsonl"),
    ]
    .into_iter()
    .find(|path| path.is_file()) else {
        return HashSet::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashSet::new();
    };
    suspect_pages_in(&raw)
}

pub(crate) fn suspect_pages_in(raw: &str) -> HashSet<u32> {
    let mut by_page: BTreeMap<u32, Vec<GeoBlock>> = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(block) = serde_json::from_str::<RawBlock>(line) else {
            continue;
        };
        let Some((x0, y0, x1, y1)) = valid_rect(&block.bbox) else {
            continue;
        };
        by_page.entry(block.page).or_default().push(GeoBlock {
            x0,
            y0,
            x1,
            y1,
            text_chars: block.text.trim().chars().count(),
            is_table: block.kind == "table",
        });
    }
    by_page
        .into_iter()
        .filter(|(_, blocks)| needs_repair(blocks))
        .map(|(page, _)| page)
        .collect()
}

/// Geometric reading order as a permutation of indices into `blocks`.
pub(crate) fn geometric_order(blocks: &[GeoBlock]) -> Vec<usize> {
    let indices: Vec<usize> = (0..blocks.len()).collect();
    let mut out = Vec::with_capacity(blocks.len());
    xcut(&indices, blocks, &mut out);
    out
}

const X_SLACK: f64 = 0.5;
const X_GAP: f64 = 0.8;
const Y_SLACK: f64 = 2.0;
const Y_GAP: f64 = 1.0;

fn segments(intervals: &[(f64, f64)], slack: f64, min_gap: f64) -> Vec<(f64, f64)> {
    let mut segs: Vec<(f64, f64)> = intervals
        .iter()
        .map(|(a, b)| (a + slack, b - slack))
        .filter(|(a, b)| b > a)
        .collect();
    segs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let Some(&(mut cur_s, mut cur_e)) = segs.first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &(a, b) in &segs[1..] {
        if a <= cur_e + min_gap {
            cur_e = cur_e.max(b);
        } else {
            out.push((cur_s, cur_e));
            cur_s = a;
            cur_e = b;
        }
    }
    out.push((cur_s, cur_e));
    out
}

fn split_by_segments(
    items: &[usize],
    segs: &[(f64, f64)],
    blocks: &[GeoBlock],
    center: impl Fn(&GeoBlock) -> f64,
) -> Vec<Vec<usize>> {
    let mut groups = vec![Vec::new(); segs.len()];
    for &item in items {
        let c = center(&blocks[item]);
        let found = segs.iter().position(|(s, e)| *s <= c && c <= *e);
        let idx = found.unwrap_or_else(|| {
            segs.iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let da = ((a.0 + a.1) / 2.0 - c).abs();
                    let db = ((b.0 + b.1) / 2.0 - c).abs();
                    da.total_cmp(&db)
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0)
        });
        groups[idx].push(item);
    }
    groups
}

fn xcut(items: &[usize], blocks: &[GeoBlock], out: &mut Vec<usize>) {
    if items.len() <= 1 {
        out.extend_from_slice(items);
        return;
    }
    let region_width = items.iter().map(|&i| blocks[i].x1).fold(f64::MIN, f64::max)
        - items.iter().map(|&i| blocks[i].x0).fold(f64::MAX, f64::min);

    // Strip one spanning block at the top above a clear gap.
    let mut by_y = items.to_vec();
    by_y.sort_by(|&a, &b| {
        blocks[a]
            .y0
            .total_cmp(&blocks[b].y0)
            .then(blocks[a].x0.total_cmp(&blocks[b].x0))
            .then(a.cmp(&b))
    });
    let top = by_y[0];
    let top_width = blocks[top].x1 - blocks[top].x0;
    let min_rest_y = items
        .iter()
        .filter(|&&i| i != top)
        .map(|&i| blocks[i].y0)
        .fold(f64::INFINITY, f64::min);
    if region_width > 0.0 && top_width >= 0.30 * region_width && min_rest_y - blocks[top].y1 >= 8.0
    {
        out.push(top);
        let rest: Vec<usize> = items.iter().copied().filter(|&i| i != top).collect();
        xcut(&rest, blocks, out);
        return;
    }

    // Clean vertical columns first (main body + sidebars).
    let x_intervals: Vec<(f64, f64)> = items
        .iter()
        .map(|&i| (blocks[i].x0, blocks[i].x1))
        .collect();
    let x_segs = segments(&x_intervals, X_SLACK, X_GAP);
    if x_segs.len() >= 2 {
        let cols = split_by_segments(items, &x_segs, blocks, |b| (b.x0 + b.x1) / 2.0);
        if cols.iter().all(|col| !col.is_empty()) {
            struct Col {
                width: f64,
                min_x: f64,
                items: Vec<usize>,
            }
            let mut infos: Vec<Col> = cols
                .into_iter()
                .map(|col| {
                    let min_x = col
                        .iter()
                        .map(|&i| blocks[i].x0)
                        .fold(f64::INFINITY, f64::min);
                    let max_x = col
                        .iter()
                        .map(|&i| blocks[i].x1)
                        .fold(f64::NEG_INFINITY, f64::max);
                    Col {
                        width: max_x - min_x,
                        min_x,
                        items: col,
                    }
                })
                .collect();
            let num_cols = infos.len();
            let main_width = infos
                .iter()
                .map(|col| col.width)
                .fold(f64::NEG_INFINITY, f64::max);
            infos.sort_by(|a, b| {
                let a_side = a.width < 0.68 * main_width && num_cols >= 3;
                let b_side = b.width < 0.68 * main_width && num_cols >= 3;
                a_side
                    .cmp(&b_side)
                    .then_with(|| {
                        (b.width / 20.0)
                            .round()
                            .total_cmp(&(a.width / 20.0).round())
                    })
                    .then_with(|| a.min_x.total_cmp(&b.min_x))
            });
            for col in infos {
                xcut(&col.items, blocks, out);
            }
            return;
        }
    }

    // Horizontal bands top to bottom.
    let y_intervals: Vec<(f64, f64)> = items
        .iter()
        .map(|&i| (blocks[i].y0, blocks[i].y1))
        .collect();
    let y_segs = segments(&y_intervals, Y_SLACK, Y_GAP);
    if y_segs.len() >= 2 {
        let bands = split_by_segments(items, &y_segs, blocks, |b| (b.y0 + b.y1) / 2.0);
        if bands.iter().all(|band| !band.is_empty()) {
            for band in bands {
                xcut(&band, blocks, out);
            }
            return;
        }
    }

    // Center-gap split for overlapping two-column OCR boxes.
    if items.len() >= 4 {
        let mut centers: Vec<(f64, usize)> = items
            .iter()
            .map(|&i| ((blocks[i].x0 + blocks[i].x1) / 2.0, i))
            .collect();
        centers.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let min_gap = 35.0f64.max(0.22 * region_width);
        let mut best: Option<(f64, f64)> = None;
        for pair in centers.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            if gap >= min_gap && best.is_none_or(|(best_gap, _)| gap > best_gap) {
                best = Some((gap, (pair[0].0 + pair[1].0) / 2.0));
            }
        }
        if let Some((_, split)) = best {
            let left: Vec<usize> = centers
                .iter()
                .filter(|(center, _)| *center < split)
                .map(|(_, idx)| *idx)
                .collect();
            let right: Vec<usize> = centers
                .iter()
                .filter(|(center, _)| *center >= split)
                .map(|(_, idx)| *idx)
                .collect();
            if left.len() >= 2 && right.len() >= 2 {
                xcut(&left, blocks, out);
                xcut(&right, blocks, out);
                return;
            }
        }
    }

    let mut fallback = items.to_vec();
    fallback.sort_by(|&a, &b| {
        let ya = (blocks[a].y0 * 10.0).round() / 10.0;
        let yb = (blocks[b].y0 * 10.0).round() / 10.0;
        ya.total_cmp(&yb)
            .then(blocks[a].x0.total_cmp(&blocks[b].x0))
            .then(a.cmp(&b))
    });
    out.extend(fallback);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x0: f64, y0: f64, x1: f64, y1: f64, text_chars: usize) -> GeoBlock {
        GeoBlock {
            x0,
            y0,
            x1,
            y1,
            text_chars,
            is_table: false,
        }
    }

    #[test]
    fn detects_only_interleaved_long_column_blocks() {
        let clean = vec![
            block(40.0, 60.0, 220.0, 160.0, 120),
            block(40.0, 180.0, 220.0, 280.0, 120),
            block(260.0, 60.0, 440.0, 160.0, 120),
            block(260.0, 180.0, 440.0, 280.0, 120),
        ];
        assert!(!needs_repair(&clean));
        let broken = vec![
            block(40.0, 700.0, 220.0, 780.0, 120),
            block(40.0, 540.0, 220.0, 720.0, 120),
            block(260.0, 60.0, 440.0, 160.0, 120),
            block(260.0, 550.0, 440.0, 650.0, 120),
        ];
        assert!(needs_repair(&broken));
        let short = vec![
            block(40.0, 700.0, 220.0, 780.0, 20),
            block(40.0, 540.0, 220.0, 720.0, 20),
            block(260.0, 60.0, 440.0, 160.0, 120),
            block(260.0, 550.0, 440.0, 650.0, 120),
        ];
        assert!(!needs_repair(&short));
    }

    #[test]
    fn xy_cut_reads_title_then_columns_and_sidebars_last() {
        let blocks = vec![
            // Sidebar (narrow) written first in the broken extraction order.
            block(20.0, 80.0, 80.0, 300.0, 120),
            block(20.0, 320.0, 80.0, 500.0, 120),
            // Main column 1: lower block read before the upper block.
            block(120.0, 260.0, 320.0, 420.0, 200),
            block(120.0, 80.0, 320.0, 240.0, 200),
            // Main column 2
            block(340.0, 80.0, 540.0, 240.0, 200),
            block(340.0, 260.0, 540.0, 420.0, 200),
            // Spanning title (should be read first)
            block(120.0, 20.0, 540.0, 50.0, 40),
        ];
        assert!(needs_repair(&blocks));
        let order = geometric_order(&blocks);
        // Title, left column top/bottom, right column top/bottom, sidebar.
        assert_eq!(order, vec![6, 3, 2, 4, 5, 0, 1], "{order:?}");
    }

    #[test]
    fn read_blocks_applies_gated_repair_and_keeps_clean_pages() {
        let dir = tempfile::tempdir().unwrap();
        let long = "Dieser Absatz ist absichtlich länger als achtzig Zeichen, damit er als Fließtext gilt.";
        let mut raw = String::new();
        raw.push_str(&format!(
            "{}\n{}\n{}\n{}\n",
            serde_json::json!({"block_id":"clean-1","page":1,"type":"paragraph","text":long,"bbox":[40,70,440,100]}),
            serde_json::json!({"block_id":"clean-2","page":1,"type":"paragraph","text":long,"bbox":[40,130,220,240]}),
            serde_json::json!({"block_id":"clean-3","page":1,"type":"paragraph","text":long,"bbox":[260,130,440,240]}),
            serde_json::json!({"block_id":"clean-4","page":1,"type":"paragraph","text":long,"bbox":[40,260,220,380]}),
        ));
        raw.push_str(&format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n",
            serde_json::json!({"block_id":"p2-title","page":2,"type":"heading","text":"Titel","bbox":[40,20,440,50]}),
            serde_json::json!({"block_id":"p2-left-low","page":2,"type":"paragraph","text":long,"bbox":[40,260,220,380]}),
            serde_json::json!({"block_id":"p2-left-top","page":2,"type":"paragraph","text":long,"bbox":[40,80,220,240]}),
            serde_json::json!({"block_id":"p2-right-low","page":2,"type":"paragraph","text":long,"bbox":[260,260,440,380]}),
            serde_json::json!({"block_id":"p2-right-top","page":2,"type":"paragraph","text":long,"bbox":[260,80,440,240]}),
            serde_json::json!({"block_id":"p2-tail","page":2,"type":"paragraph","text":long,"bbox":[40,400,220,500]}),
        ));
        let path = dir.path().join("blocks.jsonl");
        std::fs::write(&path, raw).unwrap();
        let pages = crate::chunk::read_blocks(&path).unwrap();
        assert_eq!(pages.len(), 2);
        let clean_ids: Vec<_> = pages[0]
            .blocks
            .iter()
            .filter_map(|block| block.block_id.as_deref())
            .collect();
        assert_eq!(clean_ids, vec!["clean-1", "clean-2", "clean-3", "clean-4"]);
        let repaired_ids: Vec<_> = pages[1]
            .blocks
            .iter()
            .filter_map(|block| block.block_id.as_deref())
            .collect();
        assert_eq!(
            repaired_ids,
            vec![
                "p2-title",
                "p2-left-top",
                "p2-left-low",
                "p2-tail",
                "p2-right-top",
                "p2-right-low"
            ]
        );
    }
}
