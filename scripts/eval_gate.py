#!/usr/bin/env python3
"""Run every JSONL evaluation set in a vault across retrieval modes and gate.

Usage:
  python3 scripts/eval_gate.py --vault ./vault
  python3 scripts/eval_gate.py --vault ./vault --eval-dir ./eval --modes keyword,hybrid,hybrid-rerank \
      --min-recall 0.95 --min-mrr 0.90 --min-negative-accuracy 0.80

The script invokes the local `lore eval` command (no model calls unless a
hybrid/rerank mode is selected), aggregates metrics weighted by question count
across all selected eval files, prints a table, writes a JSON report and exits
with code 2 if any configured floor is missed. This is intentionally
model-agnostic: the same harness works for any vault and any set of JSONL
questions.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

MODES = {
    "keyword": ["--no-rerank"],
    "keyword-rerank": [],
    "hybrid": ["--hybrid", "--no-rerank"],
    "hybrid-rerank": ["--hybrid"],
}


def discover_files(vault: Path, eval_dir: Path | None, explicit: list[str]) -> list[Path]:
    files: list[Path] = []
    for value in explicit:
        files.append(Path(value))
    if files:
        return files
    directory = eval_dir or (vault / "eval")
    if not directory.is_dir():
        return []
    return sorted(directory.glob("*.jsonl"))


def run_eval(lore: str, vault: Path, eval_file: Path, mode: str) -> dict:
    cmd = [lore, "--vault", str(vault), "eval", "--file", str(eval_file), "--json", *MODES[mode]]
    result = subprocess.run(cmd, text=True, capture_output=True)
    if result.returncode != 0:
        raise RuntimeError(
            f"{' '.join(cmd)} failed ({result.returncode}): {result.stderr.strip()[:400]}"
        )
    return json.loads(result.stdout)


def aggregate(reports: list[dict]) -> dict:
    positives = sum(int(report.get("positive_total", 0)) for report in reports)
    negatives = sum(int(report.get("negative_total", 0)) for report in reports)
    recall5 = sum(float(report.get("recall_at_5", 0.0)) * int(report.get("positive_total", 0)) for report in reports)
    recall10 = sum(float(report.get("recall_at_10", 0.0)) * int(report.get("positive_total", 0)) for report in reports)
    mrr = sum(float(report.get("mrr", 0.0)) * int(report.get("positive_total", 0)) for report in reports)
    neg_correct = sum(int(report.get("negative_correct", 0)) for report in reports)
    return {
        "positive_total": positives,
        "negative_total": negatives,
        "recall_at_5": recall5 / positives if positives else 0.0,
        "recall_at_10": recall10 / positives if positives else 0.0,
        "mrr": mrr / positives if positives else 0.0,
        "negative_correct": neg_correct,
        "negative_accuracy": neg_correct / negatives if negatives else None,
        "found": sum(int(report.get("found", 0)) for report in reports),
    }


def check_floors(summary: dict, recall: float | None, mrr: float | None, negative: float | None) -> list[str]:
    failures: list[str] = []
    if recall is not None and summary["positive_total"] and summary["recall_at_5"] < recall:
        failures.append(f"recall@5 {summary['recall_at_5']:.4f} < {recall:.4f}")
    if mrr is not None and summary["positive_total"] and summary["mrr"] < mrr:
        failures.append(f"MRR {summary['mrr']:.4f} < {mrr:.4f}")
    if negative is not None and summary["negative_total"] and (
        summary["negative_accuracy"] is None or summary["negative_accuracy"] < negative
    ):
        failures.append(
            f"negative accuracy {summary['negative_accuracy'] or 0.0:.4f} < {negative:.4f}"
        )
    return failures


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vault", required=True, help="Path to a Lore vault")
    parser.add_argument("--lore", default=os.environ.get("LORE_BIN", "lore"), help="Lore CLI binary")
    parser.add_argument("--eval-dir", default=None, help="Directory of *.jsonl (default <vault>/eval)")
    parser.add_argument("--file", action="append", default=[], help="Explicit eval JSONL file (repeatable)")
    parser.add_argument("--modes", default=",".join(MODES), help=f"Comma-separated modes: {','.join(MODES)}")
    parser.add_argument("--min-recall", type=float, default=None)
    parser.add_argument("--min-mrr", type=float, default=None)
    parser.add_argument("--min-negative-accuracy", type=float, default=None)
    parser.add_argument("--out", default=None, help="Write JSON report to this path")
    args = parser.parse_args(argv)

    vault = Path(args.vault).expanduser().resolve()
    files = discover_files(vault, Path(args.eval_dir).expanduser() if args.eval_dir else None, args.file)
    if not files:
        print("No evaluation files found (put *.jsonl in <vault>/eval or pass --file).", file=sys.stderr)
        return 1
    modes = [mode.strip() for mode in args.modes.split(",") if mode.strip()]
    unknown = [mode for mode in modes if mode not in MODES]
    if unknown:
        print(f"Unknown mode(s): {', '.join(unknown)}", file=sys.stderr)
        return 1

    report: dict = {"vault": str(vault), "files": [str(path) for path in files], "modes": {}}
    failed = False
    print(f"Eval gate: {len(files)} file(s), modes={','.join(modes)}")
    print(f"{'mode':<16} {'pos':>4} {'neg':>4} {'recall@5':>9} {'recall@10':>9} {'MRR':>8} {'neg-acc':>8}")
    for mode in modes:
        per_file: list[dict] = []
        for path in files:
            try:
                per_file.append({"file": str(path), **run_eval(args.lore, vault, path, mode)})
            except (RuntimeError, json.JSONDecodeError) as error:
                print(f"\nERROR [{mode}] {path.name}: {error}", file=sys.stderr)
                return 1
        summary = aggregate(per_file)
        failures = check_floors(summary, args.min_recall, args.min_mrr, args.min_negative_accuracy)
        failed = failed or bool(failures)
        report["modes"][mode] = {"summary": summary, "files": per_file, "failures": failures}
        neg = f"{summary['negative_accuracy']:.4f}" if summary["negative_accuracy"] is not None else "n/a"
        print(
            f"{mode:<16} {summary['positive_total']:>4} {summary['negative_total']:>4} "
            f"{summary['recall_at_5']:>9.4f} {summary['recall_at_10']:>9.4f} "
            f"{summary['mrr']:>8.4f} {neg:>8}"
        )
        for failure in failures:
            print(f"  FLOOR MISSED: {failure}")

    if args.out:
        out_path = Path(args.out).expanduser()
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return 2 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
