"""Persistent Docling worker daemon for repeated extractions.

Docling's layout, table and OCR models take roughly 8-12 seconds to load in a
new process. For one worksheet that startup dominates the extraction. This
module keeps a single detached worker process alive between sidecar invocations
and reuses one warm converter for identical conversion settings.

The client side is stdlib-only and imported by ``docling_backend`` (which runs
under Lore's sidecar interpreter without Docling installed). The server runs
under the Docling interpreter with ``python -m lore_extract.docling_daemon``
and imports Docling lazily on the first conversion.

The daemon is an optimization only: any connection/startup failure falls back
to the original one-shot Docling worker in ``docling_backend.collect``.
"""

from __future__ import annotations

import argparse
import gc
import hashlib
import hmac
import io
import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from pathlib import Path
from typing import Any, Callable

INFO_VERSION = 1
DEFAULT_IDLE_SECONDS = 600.0
DEFAULT_RELEASE_SECONDS = 120.0
CLIENT_TIMEOUT_SECONDS = 120.0
LOCK_STALE_SECONDS = 35.0
ENV_PREFIXES = ("LORE_DOCLING_", "DOCLING_", "TESSDATA_PREFIX", "OMP_NUM_THREADS")


class DaemonUnavailable(RuntimeError):
    """The warm worker could not be reached or started."""


class DaemonError(RuntimeError):
    """The warm worker returned a conversion error."""

    def __init__(self, message: str, cuda: bool = False) -> None:
        super().__init__(message)
        self.cuda = cuda


class DaemonCudaError(DaemonError):
    def __init__(self, message: str) -> None:
        super().__init__(message, cuda=True)


def sidecar_dir() -> Path:
    return Path(__file__).resolve().parent.parent


def module_signature() -> str:
    root = Path(__file__).resolve().parent
    digest = hashlib.sha256()
    for name in ("docling_worker.py", "docling_daemon.py"):
        digest.update(name.encode("utf-8"))
        digest.update(b"\0")
        try:
            digest.update((root / name).read_bytes())
        except OSError:
            digest.update(b"missing")
        digest.update(b"\0")
    return digest.hexdigest()[:16]


def _interpreter_key(interpreter: str) -> str:
    normalized = os.path.normcase(os.path.abspath(interpreter))
    return hashlib.sha256(normalized.encode("utf-8")).hexdigest()[:10]


def info_path(interpreter: str) -> Path:
    return (
        Path(tempfile.gettempdir())
        / f"lore-docling-daemon-{_interpreter_key(interpreter)}.json"
    )


def lock_path(interpreter: str) -> Path:
    return info_path(interpreter).with_suffix(".lock")


def log_path(interpreter: str) -> Path:
    return info_path(interpreter).with_suffix(".log")


def daemon_enabled() -> bool:
    value = os.environ.get("LORE_DOCLING_DAEMON", "").strip().lower()
    return value not in {"0", "false", "no", "off"}


def allowed_env_key(key: str) -> bool:
    return any(key.startswith(prefix) for prefix in ENV_PREFIXES)


def relevant_env(env: dict[str, str]) -> dict[str, str]:
    return {key: value for key, value in env.items() if allowed_env_key(key)}


def _read_info(path: Path, signature: str) -> dict | None:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(data, dict):
        return None
    if (
        data.get("version") != INFO_VERSION
        or data.get("signature") != signature
        or not isinstance(data.get("port"), int)
        or not isinstance(data.get("token"), str)
        or not isinstance(data.get("pid"), int)
    ):
        return None
    return data


def _send_request(
    info: dict,
    payload: dict[str, Any],
    *,
    timeout: float = 5.0,
) -> dict:
    with socket.create_connection(
        ("127.0.0.1", int(info["port"])), timeout=timeout
    ) as conn:
        conn.settimeout(timeout)
        conn.sendall((json.dumps(payload, ensure_ascii=False) + "\n").encode("utf-8"))
        with conn.makefile("r", encoding="utf-8", errors="replace") as reader:
            line = reader.readline()
    if not line:
        raise DaemonUnavailable("daemon closed the connection")
    return json.loads(line)


def _shutdown_stale(info: dict) -> None:
    try:
        _send_request(
            info,
            {"action": "shutdown", "token": info.get("token", "")},
            timeout=1.0,
        )
    except Exception:
        pass


def _spawn_daemon(interpreter: str, env: dict[str, str], info_file: Path) -> None:
    daemon_log = log_path(interpreter)
    try:
        if daemon_log.stat().st_size > 2_000_000:
            daemon_log.unlink()
    except OSError:
        pass
    log = open(daemon_log, "ab")
    try:
        kwargs: dict[str, Any] = {
            "cwd": str(sidecar_dir()),
            "env": env,
            "stdin": subprocess.DEVNULL,
            "stdout": log,
            "stderr": log,
            "close_fds": True,
        }
        base_flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) | getattr(
            subprocess, "CREATE_NEW_PROCESS_GROUP", 0
        )
        command = [
            interpreter,
            "-m",
            "lore_extract.docling_daemon",
            "--info",
            str(info_file),
        ]
        if os.name == "nt":
            # Lore's sidecar job object permits breakaway so the warm worker
            # survives the per-import sidecar. Outside such a job (tests,
            # terminal shells with a restrictive job) fall back to a normal
            # child; it still serves the current process's later conversions.
            for flags in (
                base_flags
                | getattr(subprocess, "CREATE_BREAKAWAY_FROM_JOB", 0x01000000),
                base_flags,
            ):
                kwargs["creationflags"] = flags
                try:
                    subprocess.Popen(command, **kwargs)
                    return
                except OSError:
                    continue
            raise OSError("could not spawn Docling daemon")
        kwargs["start_new_session"] = True
        subprocess.Popen(command, **kwargs)
    finally:
        log.close()


def _ensure_daemon(
    interpreter: str,
    env: dict[str, str],
    log: Callable[[str], None] | None,
) -> dict:
    signature = module_signature()
    info_file = info_path(interpreter)
    existing = _read_info(info_file, signature)
    if existing is not None:
        return existing

    lock_file = lock_path(interpreter)
    acquired = False
    deadline = time.monotonic() + 25.0
    while time.monotonic() < deadline:
        try:
            fd = os.open(str(lock_file), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            try:
                os.write(fd, str(os.getpid()).encode("ascii"))
            finally:
                os.close(fd)
            acquired = True
            break
        except FileExistsError:
            existing = _read_info(info_file, signature)
            if existing is not None:
                return existing
            try:
                age = time.time() - lock_file.stat().st_mtime
            except OSError:
                age = 0.0
            if age > LOCK_STALE_SECONDS:
                try:
                    lock_file.unlink()
                except OSError:
                    pass
                continue
            time.sleep(0.1)
        except OSError as error:
            raise DaemonUnavailable(f"could not create daemon lock: {error}") from error
    if not acquired:
        raise DaemonUnavailable("timed out waiting for the daemon start lock")

    try:
        existing = _read_info(info_file, signature)
        if existing is not None:
            return existing
        stale = None
        try:
            raw = json.loads(info_file.read_text(encoding="utf-8"))
            if isinstance(raw, dict) and raw.get("version") == INFO_VERSION:
                stale = raw
        except (OSError, ValueError):
            pass
        if stale is not None:
            _shutdown_stale(stale)
            try:
                info_file.unlink()
            except OSError:
                pass
        _spawn_daemon(interpreter, env, info_file)
        start_deadline = time.monotonic() + 25.0
        while time.monotonic() < start_deadline:
            existing = _read_info(info_file, signature)
            if existing is not None:
                if log is not None:
                    log(f"Docling daemon ready on port {existing['port']}")
                return existing
            time.sleep(0.05)
        raise DaemonUnavailable("Docling daemon did not become ready")
    except DaemonUnavailable:
        raise
    except OSError as error:
        raise DaemonUnavailable(f"could not start Docling daemon: {error}") from error
    finally:
        try:
            lock_file.unlink()
        except OSError:
            pass


def shutdown_daemon(interpreter: str) -> None:
    """Best-effort shutdown, used by tests and maintenance commands."""
    info_file = info_path(interpreter)
    try:
        raw = json.loads(info_file.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return
    if isinstance(raw, dict):
        _shutdown_stale(raw)


def build_request(
    args: Any,
    pdf: Path,
    out: Path,
    first_page: int | None,
    last_page: int | None,
) -> dict[str, Any]:
    tesseract = getattr(args, "tesseract", "tesseract")
    tessdata = getattr(args, "tessdata", None)
    return {
        "pdf": str(Path(pdf).resolve()),
        "out": str(Path(out).resolve()),
        "first_page": first_page,
        "last_page": last_page,
        "device": getattr(args, "device", "auto"),
        "table_mode": getattr(args, "table_mode", "accurate"),
        "ocr": bool(getattr(args, "ocr", True)),
        "force_ocr": bool(getattr(args, "force_ocr", False)),
        "ocr_engine": getattr(args, "ocr_engine", "auto"),
        "ocr_language": getattr(args, "ocr_language", "deu+eng"),
        "tesseract": str(tesseract) if tesseract else "tesseract",
        "tessdata": str(tessdata) if tessdata else None,
        "batch_pages": int(getattr(args, "docling_batch", 32)),
        "render_pages": False,
        "include_figures": False,
        "material_out": None,
        "max_pages": int(getattr(args, "max_pages", 5000)),
        "max_figures": int(getattr(args, "max_figures", 5000)),
    }


def collect_via_daemon(
    *,
    interpreter: str,
    env: dict[str, str],
    args: Any,
    pdf: Path,
    out_path: Path,
    first_page: int | None,
    last_page: int | None,
    on_progress: Callable[[int, int], None] | None = None,
    on_heartbeat: Callable[[], None] | None = None,
    log: Callable[[str], None] | None = None,
) -> dict:
    if not daemon_enabled():
        raise DaemonUnavailable("Docling daemon disabled")
    signature = module_signature()
    info_file = info_path(interpreter)
    request = {
        "token": "",
        "action": "convert",
        "args": build_request(args, pdf, out_path, first_page, last_page),
        "env": relevant_env(env),
    }
    for attempt in range(2):
        info = _read_info(info_file, signature)
        if info is None:
            info = _ensure_daemon(interpreter, env, log)
        request["token"] = info["token"]
        try:
            with socket.create_connection(
                ("127.0.0.1", int(info["port"])), timeout=3.0
            ) as conn:
                conn.settimeout(CLIENT_TIMEOUT_SECONDS)
                conn.sendall(
                    (json.dumps(request, ensure_ascii=False) + "\n").encode("utf-8")
                )
                with conn.makefile("r", encoding="utf-8", errors="replace") as reader:
                    while True:
                        line = reader.readline()
                        if not line:
                            raise DaemonUnavailable(
                                "Docling daemon closed the connection"
                            )
                        message = json.loads(line)
                        kind = message.get("type")
                        if kind == "heartbeat":
                            if on_heartbeat is not None:
                                on_heartbeat()
                        elif kind == "progress":
                            if on_progress is not None:
                                on_progress(
                                    int(message.get("done", 0)),
                                    int(message.get("total", 0)),
                                )
                        elif kind == "log":
                            if log is not None:
                                log(str(message.get("line", "")))
                        elif kind == "done":
                            return json.loads(out_path.read_text(encoding="utf-8"))
                        elif kind == "error":
                            detail = str(
                                message.get("detail") or message.get("message") or ""
                            )
                            if message.get("cuda"):
                                raise DaemonCudaError(detail)
                            raise DaemonError(detail or "Docling daemon failed")
                        else:
                            continue
        except (DaemonUnavailable, DaemonError):
            raise
        except (OSError, ValueError) as error:
            # A dead/idle daemon is expected; drop its info file and retry once
            # with a freshly started process before falling back to one-shot.
            try:
                info_file.unlink()
            except OSError:
                pass
            if attempt == 1:
                raise DaemonUnavailable(str(error)) from error
    raise DaemonUnavailable("Docling daemon unavailable")


# ------------------------------------------------------------------- server


def _is_cuda_failure(text: str) -> bool:
    lower = text.lower()
    return (
        "cuda failure" in lower
        or "cudnn failure" in lower
        or ("onnxruntimeerror" in lower and "cuda" in lower)
    ) and ("rapidocr" in lower or "cuda" in lower or "onnxruntime" in lower)


class _SocketLineWriter(io.TextIOBase):
    encoding = "utf-8"

    def __init__(self, send: Callable[[dict], None]) -> None:
        self._send = send
        self._buffer = ""
        self._lock = threading.Lock()

    def writable(self) -> bool:
        return True

    def write(self, text: str) -> int:
        if not text:
            return 0
        text = str(text)
        with self._lock:
            self._buffer += text
            while "\n" in self._buffer:
                line, self._buffer = self._buffer.split("\n", 1)
                self._forward(line.rstrip("\r"))
        return len(text)

    def flush(self) -> None:
        with self._lock:
            if self._buffer:
                line, self._buffer = self._buffer, ""
                self._forward(line.rstrip("\r"))

    def _forward(self, line: str) -> None:
        if line == "lore-heartbeat":
            self._send({"type": "heartbeat"})
        elif line.startswith("lore-progress "):
            parts = line.split()
            try:
                self._send(
                    {
                        "type": "progress",
                        "done": int(parts[1]),
                        "total": int(parts[2]),
                    }
                )
            except (IndexError, ValueError):
                self._send({"type": "log", "line": line})
        elif line:
            self._send({"type": "log", "line": line})


class DoclingDaemon:
    def __init__(
        self,
        info_file: Path,
        token: str,
        idle_timeout: float,
        release_timeout: float = DEFAULT_RELEASE_SECONDS,
    ) -> None:
        self.info_file = info_file
        self.token = token
        self.idle_timeout = idle_timeout
        self.release_timeout = release_timeout
        self.pid = os.getpid()
        self.started = time.time()
        self.signature = module_signature()
        self.conversion_lock = threading.Lock()
        self.state_lock = threading.Lock()
        self.active = 0
        self.last_activity = time.monotonic()
        self.converter = None
        self.converter_key: str | None = None
        self.server: socket.socket | None = None
        self.stop = threading.Event()

    # -- lifecycle --------------------------------------------------------
    def _write_info(self, port: int) -> None:
        payload = {
            "version": INFO_VERSION,
            "pid": self.pid,
            "port": port,
            "token": self.token,
            "signature": self.signature,
            "interpreter": sys.executable,
            "started": self.started,
        }
        tmp_fd, tmp_name = tempfile.mkstemp(
            prefix=f".{self.info_file.stem}.",
            suffix=".tmp",
            dir=str(self.info_file.parent),
        )
        tmp = Path(tmp_name)
        try:
            if os.name != "nt":
                try:
                    os.fchmod(tmp_fd, 0o600)
                except OSError:
                    pass
            with os.fdopen(tmp_fd, "w", encoding="utf-8") as handle:
                handle.write(json.dumps(payload, ensure_ascii=False))
            os.replace(tmp, self.info_file)
        except Exception:
            try:
                tmp.unlink()
            except OSError:
                pass
            raise
        if os.name != "nt":
            try:
                os.chmod(self.info_file, 0o600)
            except OSError:
                pass

    def _remove_info(self) -> None:
        try:
            raw = json.loads(self.info_file.read_text(encoding="utf-8"))
            if isinstance(raw, dict) and raw.get("token") == self.token:
                self.info_file.unlink()
        except (OSError, ValueError):
            pass

    def _touch(self) -> None:
        with self.state_lock:
            self.last_activity = time.monotonic()

    def _begin(self) -> None:
        with self.state_lock:
            self.active += 1
            self.last_activity = time.monotonic()

    def _end(self) -> None:
        with self.state_lock:
            self.active = max(0, self.active - 1)
            self.last_activity = time.monotonic()

    def idle_for(self) -> float:
        with self.state_lock:
            if self.active > 0:
                return 0.0
            return time.monotonic() - self.last_activity

    def _drop_converter(self) -> None:
        """Drop the cached converter and return its VRAM to other processes."""
        self.converter = None
        self.converter_key = None
        gc.collect()
        try:
            import torch

            if torch.cuda.is_available():
                torch.cuda.empty_cache()
        except Exception:
            pass

    def _maybe_release_idle_converter(self) -> None:
        if self.converter is None or self.idle_for() < self.release_timeout:
            return
        if not self.conversion_lock.acquire(blocking=False):
            return
        try:
            if self.converter is not None and self.idle_for() >= self.release_timeout:
                self._drop_converter()
                print(
                    "released idle Docling converter",
                    file=sys.stderr,
                    flush=True,
                )
        finally:
            self.conversion_lock.release()

    def run(self) -> int:
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        server.bind(("127.0.0.1", 0))
        server.listen(16)
        server.settimeout(1.0)
        self.server = server
        port = int(server.getsockname()[1])
        self._write_info(port)
        print(
            f"lore docling daemon pid={self.pid} port={port} idle={self.idle_timeout}s",
            file=sys.stderr,
            flush=True,
        )

        def handle_signal(_signum, _frame):
            self.stop.set()

        for sig in (getattr(signal, "SIGTERM", None), getattr(signal, "SIGINT", None)):
            if sig is not None:
                try:
                    signal.signal(sig, handle_signal)
                except (OSError, ValueError):
                    pass

        try:
            while not self.stop.is_set():
                if self.idle_for() >= self.idle_timeout:
                    break
                self._maybe_release_idle_converter()
                try:
                    conn, _addr = server.accept()
                except socket.timeout:
                    continue
                except OSError:
                    break
                self._touch()
                thread = threading.Thread(
                    target=self._handle_conn, args=(conn,), daemon=True
                )
                thread.start()
        finally:
            self.stop.set()
            try:
                server.close()
            except OSError:
                pass
            self._remove_info()
        return 0

    # -- conversion -------------------------------------------------------
    def _handle_conn(self, conn: socket.socket) -> None:
        send_lock = threading.Lock()

        def send(message: dict) -> None:
            data = (json.dumps(message, ensure_ascii=False) + "\n").encode("utf-8")
            with send_lock:
                try:
                    conn.sendall(data)
                except OSError:
                    pass

        try:
            conn.settimeout(10.0)
            with conn.makefile("r", encoding="utf-8", errors="replace") as reader:
                line = reader.readline()
            if not line:
                return
            try:
                request = json.loads(line)
            except ValueError:
                send({"type": "error", "message": "invalid request JSON"})
                return
            req_token = request.get("token") if isinstance(request, dict) else None
            if (
                not isinstance(req_token, str)
                or not hmac.compare_digest(req_token, self.token)
            ):
                send({"type": "error", "message": "unauthorized"})
                return
            if request.get("action") == "shutdown":
                send({"type": "done"})
                self.stop.set()
                return
            if request.get("action") != "convert":
                send({"type": "error", "message": "unknown action"})
                return
            self._convert(request, conn, send)
        finally:
            try:
                conn.close()
            except OSError:
                pass

    def _converter_key(self, args, env_overrides: dict[str, str]) -> str:
        fields = [
            getattr(args, name, None)
            for name in (
                "device",
                "table_mode",
                "ocr",
                "force_ocr",
                "ocr_engine",
                "ocr_language",
                "tesseract",
                "tessdata",
                "render_pages",
                "include_figures",
            )
        ]
        env_pairs = sorted(
            [key, env_overrides.get(key, os.environ.get(key))] for key in env_overrides
        )
        env_all = sorted(
            [
                key,
                value,
            ]
            for key, value in os.environ.items()
            if allowed_env_key(key)
            and key not in {"LORE_DOCLING_DAEMON", "LORE_DOCLING_DAEMON_IDLE_SECONDS"}
        )
        return json.dumps([fields, env_pairs, env_all], sort_keys=True)

    def _convert(self, request: dict, conn: socket.socket, send: dict) -> None:
        try:
            self._convert_locked(request, conn, send)
        except Exception as error:
            try:
                send({"type": "error", "message": f"daemon error: {error}"})
            except Exception:
                pass
            self._remove_info()
            os._exit(1)

    def _convert_locked(self, request: dict, conn: socket.socket, send: dict) -> None:
        # Wait for the single GPU conversion lock while keeping heartbeats
        # flowing so blocking clients do not time out while queued.
        while not self.conversion_lock.acquire(timeout=8.0):
            send({"type": "heartbeat"})
            if self.stop.is_set():
                send({"type": "error", "message": "daemon shutting down"})
                return
        self._begin()
        heartbeat_stop = threading.Event()

        def heartbeat_loop() -> None:
            while not heartbeat_stop.wait(10.0):
                send({"type": "heartbeat"})

        heartbeat_thread = threading.Thread(target=heartbeat_loop, daemon=True)
        heartbeat_thread.start()
        env_overrides = request.get("env") or {}
        old_env: dict[str, str | None] = {}
        old_stderr = sys.stderr
        writer = _SocketLineWriter(send)
        fatal = False
        try:
            send({"type": "heartbeat"})
            if not isinstance(env_overrides, dict):
                env_overrides = {}
            for key, value in env_overrides.items():
                if not isinstance(key, str) or not allowed_env_key(key):
                    continue
                old_env[key] = os.environ.get(key)
                if value is None:
                    os.environ.pop(key, None)
                else:
                    os.environ[key] = str(value)
            args_dict = request.get("args") or {}
            args = argparse.Namespace(**args_dict)
            args.pdf = Path(str(args_dict.get("pdf", "")))
            args.out = Path(str(args_dict.get("out", "")))
            sys.stderr = writer
            from . import docling_worker

            key = self._converter_key(args, env_overrides)
            if self.converter is None or self.converter_key != key:
                send({"type": "log", "line": "loading Docling converter"})
                self._drop_converter()
                self.converter = docling_worker.build_converter(args)
                self.converter_key = key
            payload = docling_worker.convert(args, converter=self.converter)
            args.out.write_text(
                json.dumps(payload, ensure_ascii=False), encoding="utf-8"
            )
            writer.flush()
            send({"type": "done"})
        except Exception as error:
            try:
                writer.flush()
            except Exception:
                pass
            sys.stderr = old_stderr
            detail = "".join(
                traceback.format_exception_only(type(error), error)
            ).strip()
            traceback.print_exc(file=sys.stderr)
            fatal = _is_cuda_failure(f"{detail}\n{traceback.format_exc()}")
            self._drop_converter()
            send(
                {
                    "type": "error",
                    "message": detail,
                    "detail": detail,
                    "cuda": fatal,
                }
            )
        finally:
            try:
                writer.flush()
            except Exception:
                pass
            sys.stderr = old_stderr
            for key, previous in old_env.items():
                if previous is None:
                    os.environ.pop(key, None)
                else:
                    os.environ[key] = previous
            heartbeat_stop.set()
            heartbeat_thread.join(timeout=2.0)
            self.conversion_lock.release()
            self._end()
        if fatal:
            try:
                conn.shutdown(socket.SHUT_WR)
            except OSError:
                pass
            self._remove_info()
            os._exit(1)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="lore_extract.docling_daemon")
    parser.add_argument("--info", required=True, type=Path)
    parser.add_argument("--idle-timeout", type=float, default=None)
    args = parser.parse_args(argv)
    idle_timeout = args.idle_timeout
    if idle_timeout is None:
        try:
            idle_timeout = float(
                os.environ.get("LORE_DOCLING_DAEMON_IDLE_SECONDS", "")
                or DEFAULT_IDLE_SECONDS
            )
        except ValueError:
            idle_timeout = DEFAULT_IDLE_SECONDS
    try:
        release_timeout = float(
            os.environ.get("LORE_DOCLING_DAEMON_RELEASE_SECONDS", "")
            or DEFAULT_RELEASE_SECONDS
        )
    except ValueError:
        release_timeout = DEFAULT_RELEASE_SECONDS
    release_timeout = max(1.0, release_timeout)
    daemon = DoclingDaemon(
        args.info,
        secrets.token_hex(16),
        max(5.0, idle_timeout),
        min(release_timeout, max(5.0, idle_timeout)),
    )
    return daemon.run()


if __name__ == "__main__":
    raise SystemExit(main())
