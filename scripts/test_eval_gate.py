import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import eval_gate  # noqa: E402


def fake_lore(
    directory: Path,
    *,
    recall=0.9,
    mrr=0.8,
    neg_correct=1,
    neg_total=1,
    results=None,
) -> Path:
    path = directory / "fake-lore"
    payload = {
        "positive_total": 2,
        "negative_total": neg_total,
        "recall_at_5": recall,
        "recall_at_10": recall,
        "mrr": mrr,
        "found": 2,
        "negative_correct": neg_correct,
    }
    if results is not None:
        payload["results"] = results
    path.write_text(
        "#!/bin/sh\ncat <<'JSON'\n" + json.dumps(payload) + "\nJSON\n",
        encoding="utf-8",
    )
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


def report_with(results, *, mode="keyword", file_path="eval.jsonl") -> dict:
    return {
        "modes": {
            mode: {
                "files": [
                    {"file": file_path, "results": results},
                ]
            }
        }
    }


def positive_result(query, rank):
    return {
        "query": query,
        "expect_none": False,
        "rank": rank,
        "passed": rank is not None,
    }


def negative_result(query, passed):
    return {
        "query": query,
        "expect_none": True,
        "rank": None,
        "passed": passed,
    }


class EvalGateTests(unittest.TestCase):
    def test_aggregate_weights_metrics_by_positive_count(self):
        summary = eval_gate.aggregate(
            [
                {"positive_total": 2, "negative_total": 1, "recall_at_5": 1.0, "recall_at_10": 1.0, "mrr": 1.0, "found": 2, "negative_correct": 1},
                {"positive_total": 8, "negative_total": 1, "recall_at_5": 0.5, "recall_at_10": 0.75, "mrr": 0.25, "found": 4, "negative_correct": 0},
            ]
        )
        self.assertAlmostEqual(summary["recall_at_5"], 0.6)
        self.assertAlmostEqual(summary["recall_at_10"], 0.8)
        self.assertAlmostEqual(summary["mrr"], 0.4)
        self.assertEqual(summary["negative_accuracy"], 0.5)
        self.assertEqual(summary["found"], 6)

    def test_gate_runs_files_and_enforces_floors(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            vault = root / "vault"
            (vault / "eval").mkdir(parents=True)
            (vault / "eval" / "a.jsonl").write_text('{"query":"x","book":"b","expect_none":true}\n')
            (vault / "eval" / "b.jsonl").write_text('{"query":"y","book":"b","expect_none":true}\n')
            lore = fake_lore(root, recall=0.9, mrr=0.8, neg_correct=1, neg_total=1)
            out = root / "report.json"
            code = eval_gate.main(
                [
                    "--vault", str(vault),
                    "--lore", str(lore),
                    "--modes", "keyword,hybrid-rerank",
                    "--min-recall", "0.8",
                    "--min-mrr", "0.7",
                    "--min-negative-accuracy", "0.9",
                    "--out", str(out),
                ]
            )
            self.assertEqual(code, 0)
            report = json.loads(out.read_text())
            self.assertEqual(set(report["modes"]), {"keyword", "hybrid-rerank"})
            # Two files, 2 positive each, 1 negative each => 4 positive, 2 negative.
            self.assertEqual(report["modes"]["keyword"]["summary"]["positive_total"], 4)
            self.assertEqual(report["modes"]["keyword"]["summary"]["negative_accuracy"], 1.0)

            strict = fake_lore(root, recall=0.5, mrr=0.4, neg_correct=0, neg_total=1)
            code = eval_gate.main(
                [
                    "--vault", str(vault),
                    "--lore", str(strict),
                    "--modes", "keyword",
                    "--min-recall", "0.8",
                    "--min-negative-accuracy", "0.5",
                ]
            )
            self.assertEqual(code, 2)

    def test_paired_bootstrap_is_zero_for_identical_reports(self):
        results = [
            positive_result("q1", 1),
            positive_result("q2", 3),
            positive_result("q3", None),
            negative_result("n1", True),
        ]
        report = report_with(results, file_path="a.jsonl")
        comparison = eval_gate.paired_bootstrap(
            report, report, samples=200, seed=7
        )["keyword"]
        self.assertEqual(comparison["positive_pairs"], 3)
        self.assertEqual(comparison["negative_pairs"], 1)
        self.assertEqual(comparison["delta_mrr"], 0.0)
        self.assertEqual(comparison["mrr_ci95"], [0.0, 0.0])
        self.assertEqual(comparison["delta_recall_at_5"], 0.0)
        self.assertEqual(comparison["recall_at_5_ci95"], [0.0, 0.0])
        self.assertEqual(comparison["delta_negative_accuracy"], 0.0)
        self.assertEqual(comparison["negative_accuracy_ci95"], [0.0, 0.0])

    def test_paired_bootstrap_computes_paired_deltas(self):
        baseline = report_with(
            [
                positive_result("q1", 1),
                positive_result("q2", 2),
                positive_result("q3", None),
                positive_result("q4", 4),
                negative_result("n1", True),
            ]
        )
        current = report_with(
            [
                positive_result("q1", 1),
                positive_result("q2", 1),
                positive_result("q3", 1),
                positive_result("q4", 4),
                negative_result("n1", False),
            ]
        )
        comparison = eval_gate.paired_bootstrap(
            current, baseline, samples=500, seed=1
        )["keyword"]
        self.assertAlmostEqual(comparison["delta_recall_at_5"], 0.25)
        self.assertAlmostEqual(comparison["delta_mrr"], 0.375)
        self.assertEqual(comparison["delta_negative_accuracy"], -1.0)
        self.assertEqual(comparison["negative_accuracy_ci95"], [-1.0, -1.0])
        self.assertLessEqual(
            comparison["mrr_ci95"][0], comparison["mrr_ci95"][1]
        )
        self.assertLessEqual(
            comparison["mrr_ci95"][0], comparison["delta_mrr"]
        )
        self.assertGreaterEqual(
            comparison["mrr_ci95"][1], comparison["delta_mrr"]
        )

    def test_baseline_gate_failures_rejects_recall_mrr_and_negative_drops(self):
        entry = {
            "delta_recall_at_5": -0.01,
            "recall_at_5_ci95": [-0.02, 0.0],
            "delta_mrr": -0.02,
            "mrr_ci95": [-0.03, -0.01],
            "delta_negative_accuracy": -0.1,
            "negative_accuracy_ci95": [-0.2, 0.0],
        }
        failures = eval_gate.baseline_gate_failures(entry)
        self.assertEqual(len(failures), 3)
        self.assertTrue(any("recall@5" in failure for failure in failures))
        self.assertTrue(any("MRR" in failure for failure in failures))
        self.assertTrue(any("negative accuracy" in failure for failure in failures))
        self.assertEqual(
            eval_gate.baseline_gate_failures(
                {
                    "delta_recall_at_5": 0.0,
                    "mrr_ci95": [-0.004, 0.01],
                    "delta_negative_accuracy": 0.0,
                }
            ),
            [],
        )

    def test_main_compare_gate_rejects_regression_against_baseline(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            vault = root / "vault"
            (vault / "eval").mkdir(parents=True)
            eval_file = vault / "eval" / "a.jsonl"
            eval_file.write_text('{"query":"q1","book":"b","expect_pages":["1"]}\n')
            baseline_results = [
                positive_result("q1", 1),
                positive_result("q2", 1),
            ]
            baseline = root / "baseline.json"
            baseline.write_text(
                json.dumps(report_with(baseline_results, file_path=str(eval_file)))
            )
            current_results = [
                positive_result("q1", 1),
                positive_result("q2", 6),
            ]
            lore = fake_lore(
                root,
                recall=0.5,
                mrr=0.5833,
                results=current_results,
            )
            code = eval_gate.main(
                [
                    "--vault", str(vault),
                    "--lore", str(lore),
                    "--modes", "keyword",
                    "--compare", str(baseline),
                    "--bootstrap-samples", "200",
                ]
            )
            self.assertEqual(code, 2)

            identical_lore = fake_lore(
                root,
                recall=1.0,
                mrr=1.0,
                results=baseline_results,
            )
            code = eval_gate.main(
                [
                    "--vault", str(vault),
                    "--lore", str(identical_lore),
                    "--modes", "keyword",
                    "--compare", str(baseline),
                    "--bootstrap-samples", "200",
                ]
            )
            self.assertEqual(code, 0)


if __name__ == "__main__":
    unittest.main()
