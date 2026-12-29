#!/usr/bin/env python3
"""Run a command and measure peak RSS for its whole observable process tree.

Designed for local 16 GB Mac memory gates where `lore` may spawn the Python
Docling sidecar and `llama-server` children. It polls `ps` at a short interval,
tracks descendants discovered during the run, and reports the peak combined
RSS (root + children) in MiB.

Example:
  python3 scripts/mem_bench.py --budget-mb 9500 --out /tmp/ingest-mem.json -- \
      ./target/debug/lore --vault /tmp/vault add book.pdf
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

KIB_PER_MIB = 1024.0


def read_process_table() -> list[tuple[int, int, int, str]]:
    """Return `(pid, ppid, rss_kb, comm)` rows for all visible processes."""
    try:
        result = subprocess.run(
            ["ps", "-axo", "pid=,ppid=,rss=,comm="],
            text=True,
            capture_output=True,
            timeout=5.0,
        )
    except (OSError, subprocess.TimeoutExpired):
        return []
    if result.returncode != 0:
        return []
    return parse_ps_output(result.stdout)


def parse_ps_output(output: str) -> list[tuple[int, int, int, str]]:
    rows: list[tuple[int, int, int, str]] = []
    for line in output.splitlines():
        parts = line.split(None, 3)
        if len(parts) < 3:
            continue
        try:
            pid = int(parts[0])
            ppid = int(parts[1])
            rss_kb = int(parts[2])
        except ValueError:
            continue
        comm = parts[3].strip() if len(parts) > 3 else ""
        rows.append((pid, ppid, rss_kb, comm))
    return rows


class MemoryMonitor:
    def __init__(self, reader=None):
        self.reader = reader or read_process_table
        self.tracked: set[int] = set()
        self.peak_mb = 0.0
        self.peak_processes: list[dict] = []
        self.samples = 0

    def track(self, pid: int) -> None:
        if pid > 0:
            self.tracked.add(pid)

    def _expand(self, rows: list[tuple[int, int, int, str]]) -> None:
        children: dict[int, list[int]] = {}
        for pid, ppid, _rss, _comm in rows:
            children.setdefault(ppid, []).append(pid)
        pending = list(self.tracked)
        while pending:
            pid = pending.pop()
            for child in children.get(pid, []):
                if child not in self.tracked:
                    self.tracked.add(child)
                    pending.append(child)

    def poll(self) -> float:
        rows = self.reader()
        if not rows:
            return 0.0
        self._expand(rows)
        active = [row for row in rows if row[0] in self.tracked]
        total_kb = sum(row[2] for row in active)
        total_mb = total_kb / KIB_PER_MIB
        self.samples += 1
        if total_mb >= self.peak_mb:
            self.peak_mb = total_mb
            top = sorted(active, key=lambda row: row[2], reverse=True)[:8]
            self.peak_processes = [
                {
                    "pid": pid,
                    "ppid": ppid,
                    "rss_mb": round(rss_kb / KIB_PER_MIB, 1),
                    "comm": comm,
                }
                for pid, ppid, rss_kb, comm in top
            ]
        return total_mb


def run_monitored(
    command: list[str],
    *,
    interval: float = 0.2,
    reader=None,
) -> tuple[int, float, MemoryMonitor]:
    if not command:
        raise ValueError("no command supplied")
    monitor = MemoryMonitor(reader=reader)
    started = time.monotonic()
    process = subprocess.Popen(command, start_new_session=True)
    monitor.track(process.pid)
    try:
        while process.poll() is None:
            monitor.poll()
            time.sleep(max(0.05, interval))
        monitor.poll()
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5.0)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    return process.returncode if process.returncode is not None else 1, time.monotonic() - started, monitor


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=None, help="Write JSON memory report")
    parser.add_argument("--label", default="", help="Label stored in the report")
    parser.add_argument("--interval", type=float, default=0.2)
    parser.add_argument("--budget-mb", type=float, default=None, help="Fail when peak tree RSS exceeds this budget")
    parser.add_argument(
        "--allow-budget-exceeded",
        action="store_true",
        help="Report budget excess but do not exit 3",
    )
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args(argv)
    command = list(args.command)
    if command and command[0] == "--":
        command = command[1:]
    if not command:
        parser.error("pass a command after `--`")
    if args.interval <= 0:
        parser.error("--interval must be positive")

    try:
        returncode, duration, monitor = run_monitored(command, interval=args.interval)
    except OSError as error:
        print(f"could not run command: {error}", file=sys.stderr)
        return 1

    peak_mb = round(monitor.peak_mb, 1)
    report = {
        "label": args.label,
        "command": command,
        "returncode": returncode,
        "duration_s": round(duration, 2),
        "peak_rss_mb": peak_mb,
        "samples": monitor.samples,
        "peak_processes": monitor.peak_processes,
        "cwd": os.getcwd(),
    }
    budget_exceeded = False
    if args.budget_mb is not None:
        budget_exceeded = peak_mb > args.budget_mb
        report["budget_mb"] = args.budget_mb
        report["budget_exceeded"] = budget_exceeded
    if args.out:
        out = Path(args.out).expanduser()
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    status = "OVER BUDGET" if budget_exceeded else "ok"
    print(
        f"mem_bench: peak_rss_mb={peak_mb:.1f} duration_s={report['duration_s']:.2f} "
        f"returncode={returncode} status={status}"
    )
    if returncode != 0:
        return returncode
    if budget_exceeded and not args.allow_budget_exceeded:
        return 3
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
