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
import random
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


def _percentile(sorted_values: list[float], fraction: float) -> float:
    """Linear-interpolated percentile on a non-empty sorted list."""
    if len(sorted_values) == 1:
        return sorted_values[0]
    position = (len(sorted_values) - 1) * fraction
    lower = int(position)
    upper = min(lower + 1, len(sorted_values) - 1)
    weight = position - lower
    return sorted_values[lower] * (1.0 - weight) + sorted_values[upper] * weight


def _mode_question_pairs(current_mode: dict, baseline_mode: dict) -> list[tuple[dict, dict]]:
    current_files = current_mode.get("files") or []
    baseline_files = baseline_mode.get("files") or []
    if len(current_files) != len(baseline_files):
        raise ValueError(
            f"file count differs: current {len(current_files)} vs baseline {len(baseline_files)}"
        )
    pairs: list[tuple[dict, dict]] = []
    for current_file, baseline_file in zip(current_files, baseline_files):
        current_results = current_file.get("results") or []
        baseline_results = baseline_file.get("results") or []
        if len(current_results) != len(baseline_results):
            raise ValueError(
                f"question count differs for {current_file.get('file')}: "
                f"current {len(current_results)} vs baseline {len(baseline_results)}"
            )
        for current_result, baseline_result in zip(current_results, baseline_results):
            if bool(current_result.get("expect_none")) != bool(baseline_result.get("expect_none")):
                raise ValueError(
                    f"question mismatch for {current_result.get('query')!r}: "
                    "expect_none differs"
                )
            if current_result.get("query") != baseline_result.get("query"):
                raise ValueError(
                    f"question order differs: {current_result.get('query')!r} vs "
                    f"{baseline_result.get('query')!r}"
                )
            pairs.append((current_result, baseline_result))
    return pairs


def _positive_metrics(result: dict) -> tuple[float, float] | None:
    if result.get("expect_none"):
        return None
    rank = result.get("rank")
    if isinstance(rank, int) and rank > 0:
        return (1.0 if rank <= 5 else 0.0, 1.0 / rank)
    return (0.0, 0.0)


def _negative_metric(result: dict) -> float | None:
    if not result.get("expect_none"):
        return None
    return 1.0 if result.get("passed") else 0.0


def paired_bootstrap(
    current_report: dict,
    baseline_report: dict,
    *,
    samples: int = 10000,
    seed: int = 0,
) -> dict:
    """Paired question-level bootstrap deltas between two eval_gate reports.

    Each mode's questions are paired by file position and question order. The
    function returns 95% percentile confidence intervals for the change in
    MRR, Recall@5, and negative accuracy relative to the baseline report.
    """
    if samples <= 0:
        raise ValueError("samples must be positive")
    rng = random.Random(seed)
    current_modes = current_report.get("modes") or {}
    baseline_modes = baseline_report.get("modes") or {}
    comparison: dict = {}
    for mode, current_mode in current_modes.items():
        baseline_mode = baseline_modes.get(mode)
        if baseline_mode is None:
            continue
        pairs = _mode_question_pairs(current_mode, baseline_mode)

        positive_deltas: list[tuple[float, float]] = []
        negative_deltas: list[float] = []
        for current_result, baseline_result in pairs:
            current_positive = _positive_metrics(current_result)
            baseline_positive = _positive_metrics(baseline_result)
            if current_positive is not None and baseline_positive is not None:
                positive_deltas.append(
                    (
                        current_positive[0] - baseline_positive[0],
                        current_positive[1] - baseline_positive[1],
                    )
                )
            current_negative = _negative_metric(current_result)
            baseline_negative = _negative_metric(baseline_result)
            if current_negative is not None and baseline_negative is not None:
                negative_deltas.append(current_negative - baseline_negative)

        entry: dict = {
            "samples": samples,
            "seed": seed,
            "positive_pairs": len(positive_deltas),
            "negative_pairs": len(negative_deltas),
            "delta_mrr": None,
            "mrr_ci95": None,
            "delta_recall_at_5": None,
            "recall_at_5_ci95": None,
            "delta_negative_accuracy": None,
            "negative_accuracy_ci95": None,
        }
        if positive_deltas:
            n = len(positive_deltas)
            d_recall = [item[0] for item in positive_deltas]
            d_mrr = [item[1] for item in positive_deltas]
            recall_boot: list[float] = []
            mrr_boot: list[float] = []
            for _ in range(samples):
                indices = [rng.randrange(n) for _ in range(n)]
                recall_boot.append(sum(d_recall[i] for i in indices) / n)
                mrr_boot.append(sum(d_mrr[i] for i in indices) / n)
            recall_boot.sort()
            mrr_boot.sort()
            entry.update(
                {
                    "delta_mrr": sum(d_mrr) / n,
                    "mrr_ci95": [
                        _percentile(mrr_boot, 0.025),
                        _percentile(mrr_boot, 0.975),
                    ],
                    "delta_recall_at_5": sum(d_recall) / n,
                    "recall_at_5_ci95": [
                        _percentile(recall_boot, 0.025),
                        _percentile(recall_boot, 0.975),
                    ],
                }
            )
        if negative_deltas:
            n = len(negative_deltas)
            negative_boot: list[float] = []
            for _ in range(samples):
                indices = [rng.randrange(n) for _ in range(n)]
                negative_boot.append(sum(negative_deltas[i] for i in indices) / n)
            negative_boot.sort()
            entry.update(
                {
                    "delta_negative_accuracy": sum(negative_deltas) / n,
                    "negative_accuracy_ci95": [
                        _percentile(negative_boot, 0.025),
                        _percentile(negative_boot, 0.975),
                    ],
                }
            )
        comparison[mode] = entry
    return comparison


def baseline_gate_failures(
    comparison: dict | None,
    *,
    max_recall_drop: float = 0.0,
    max_negative_accuracy_drop: float = 0.0,
    max_mrr_ci_drop: float = 0.005,
) -> list[str]:
    """Check paired bootstrap deltas against non-regression thresholds."""
    if comparison is None:
        return []
    failures: list[str] = []
    delta_recall = comparison.get("delta_recall_at_5")
    if delta_recall is not None and delta_recall < -max_recall_drop - 1e-12:
        failures.append(
            f"delta recall@5 {delta_recall:+.4f} < -{max_recall_drop:.4f}"
        )
    mrr_ci = comparison.get("mrr_ci95")
    if mrr_ci and mrr_ci[0] < -max_mrr_ci_drop - 1e-12:
        failures.append(
            f"delta MRR 95% CI lower {mrr_ci[0]:+.4f} < -{max_mrr_ci_drop:.4f}"
        )
    delta_negative = comparison.get("delta_negative_accuracy")
    if (
        delta_negative is not None
        and delta_negative < -max_negative_accuracy_drop - 1e-12
    ):
        failures.append(
            f"delta negative accuracy {delta_negative:+.4f} < "
            f"-{max_negative_accuracy_drop:.4f}"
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
    parser.add_argument("--compare", default=None, help="Baseline eval_gate JSON report for paired bootstrap non-regression gate")
    parser.add_argument("--bootstrap-samples", type=int, default=10000)
    parser.add_argument("--bootstrap-seed", type=int, default=0)
    parser.add_argument("--max-recall-drop", type=float, default=0.0)
    parser.add_argument("--max-negative-accuracy-drop", type=float, default=0.0)
    parser.add_argument("--max-mrr-ci-drop", type=float, default=0.005)
    parser.add_argument("--out", default=None, help="Write JSON report to this path")
    args = parser.parse_args(argv)
    if args.bootstrap_samples <= 0:
        print("--bootstrap-samples must be positive", file=sys.stderr)
        return 1
    baseline_report = None
    if args.compare:
        try:
            baseline_report = json.loads(Path(args.compare).expanduser().read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            print(f"Could not read baseline report {args.compare}: {error}", file=sys.stderr)
            return 1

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

    if baseline_report is not None:
        try:
            comparison = paired_bootstrap(
                report,
                baseline_report,
                samples=args.bootstrap_samples,
                seed=args.bootstrap_seed,
            )
        except ValueError as error:
            print(f"\nERROR comparing baseline: {error}", file=sys.stderr)
            return 1
        report["comparison"] = {
            "baseline": str(Path(args.compare).expanduser()),
            "samples": args.bootstrap_samples,
            "seed": args.bootstrap_seed,
            "modes": comparison,
        }
        for mode in modes:
            if mode not in comparison:
                print(f"\nWARNING [{mode}] missing from baseline report", file=sys.stderr)
                continue
            entry = comparison[mode]
            delta_recall = entry.get("delta_recall_at_5")
            delta_mrr = entry.get("delta_mrr")
            delta_negative = entry.get("delta_negative_accuracy")
            mrr_ci = entry.get("mrr_ci95")
            recall_ci = entry.get("recall_at_5_ci95")
            negative_ci = entry.get("negative_accuracy_ci95")
            if delta_recall is not None and recall_ci is not None:
                mrr_ci_text = (
                    f"[{mrr_ci[0]:+.4f}, {mrr_ci[1]:+.4f}]" if mrr_ci else "n/a"
                )
                print(
                    f"  delta [{mode}]: dRecall@5={delta_recall:+.4f} "
                    f"(CI [{recall_ci[0]:+.4f}, {recall_ci[1]:+.4f}]) "
                    f"dMRR={delta_mrr:+.4f} (CI {mrr_ci_text})"
                )
            if delta_negative is not None and negative_ci is not None:
                print(
                    f"  delta [{mode}]: dNegAcc={delta_negative:+.4f} "
                    f"(CI [{negative_ci[0]:+.4f}, {negative_ci[1]:+.4f}])"
                )
            compare_failures = baseline_gate_failures(
                entry,
                max_recall_drop=args.max_recall_drop,
                max_negative_accuracy_drop=args.max_negative_accuracy_drop,
                max_mrr_ci_drop=args.max_mrr_ci_drop,
            )
            report["modes"][mode]["failures"].extend(
                f"baseline: {failure}" for failure in compare_failures
            )
            if compare_failures:
                failed = True
                for failure in compare_failures:
                    print(f"  BASELINE MISSED: {failure}")

    if args.out:
        out_path = Path(args.out).expanduser()
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return 2 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
