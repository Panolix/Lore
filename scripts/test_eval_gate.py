import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import eval_gate  # noqa: E402


def fake_lore(directory: Path, *, recall=0.9, mrr=0.8, neg_correct=1, neg_total=1) -> Path:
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
    path.write_text(
        "#!/bin/sh\ncat <<'JSON'\n" + json.dumps(payload) + "\nJSON\n",
        encoding="utf-8",
    )
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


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


if __name__ == "__main__":
    unittest.main()
