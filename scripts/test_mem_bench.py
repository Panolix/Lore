import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mem_bench  # noqa: E402


class MemBenchTests(unittest.TestCase):
    def test_parse_ps_output_handles_comm_with_spaces(self):
        rows = mem_bench.parse_ps_output(
            "  10     1   2048 /usr/bin/lore\n"
            "  11    10   4096 /Applications/Lore.app/Contents/Resources/python\n"
            "bad line\n"
            "  12    10  nope cmd\n"
        )
        self.assertEqual(
            rows,
            [
                (10, 1, 2048, "/usr/bin/lore"),
                (11, 10, 4096, "/Applications/Lore.app/Contents/Resources/python"),
            ],
        )

    def test_monitor_tracks_children_and_peak(self):
        tables = [
            [
                (10, 1, 1024 * 1000, "lore"),
                (11, 10, 1024 * 2000, "python-sidecar"),
                (12, 11, 1024 * 300, "helper"),
            ],
            [
                (10, 1, 1024 * 1000, "lore"),
                (11, 10, 1024 * 2500, "python-sidecar"),
                (12, 11, 1024 * 300, "helper"),
            ],
            [
                (10, 1, 1024 * 500, "lore"),
                (11, 10, 1024 * 1000, "python-sidecar"),
            ],
        ]
        monitor = mem_bench.MemoryMonitor(reader=lambda: tables.pop(0))
        monitor.track(10)
        monitor.poll()
        self.assertAlmostEqual(monitor.peak_mb, 3300.0, places=1)
        self.assertEqual({item["pid"] for item in monitor.peak_processes}, {10, 11, 12})

        monitor.poll()
        self.assertAlmostEqual(monitor.peak_mb, 3800.0, places=1)

        monitor.poll()
        self.assertAlmostEqual(monitor.peak_mb, 3800.0, places=1)
        self.assertEqual(monitor.samples, 3)

    def test_run_monitored_tracks_background_child(self):
        code = (
            "import subprocess,sys,time\n"
            "child=subprocess.Popen([sys.executable,'-c','import time; time.sleep(2)'])\n"
            "time.sleep(0.3)\n"
        )
        returncode, _duration, monitor = mem_bench.run_monitored(
            [sys.executable, "-c", code], interval=0.05
        )
        self.assertEqual(returncode, 0)
        self.assertGreater(monitor.samples, 0)
        self.assertGreater(monitor.peak_mb, 0.0)


if __name__ == "__main__":
    unittest.main()
