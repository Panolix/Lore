"""Bridge to the optional Docling extraction worker.

Docling is not installed by default (it pulls in PyTorch and model weights).
Lore looks for it in this order:

1. `LORE_DOCLING_PYTHON` points at an interpreter that has Docling installed,
   which lets a CUDA build of PyTorch live in its own environment.
2. Docling is importable from the sidecar interpreter itself.

Nothing here imports Docling; the worker runs in a subprocess so a crash or a
missing model cannot take the sidecar down. The worker reports page progress on
stderr, and this module forwards it as Lore protocol events so the Rust runner's
stall watchdog keeps seeing output.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from collections.abc import Callable
from pathlib import Path

try:
    from . import docling_daemon, orientation
except ImportError:  # pragma: no cover - direct script execution
    import docling_daemon  # type: ignore[no-redef]
    import orientation  # type: ignore[no-redef]

WORKER = "lore_extract.docling_worker"


def sidecar_dir() -> Path:
    return Path(__file__).resolve().parent.parent


def default_python_candidates() -> list[Path]:
    """Stable Docling environment locations created by the install script.

    The environment is deliberately separate from Lore's sidecar interpreter
    because Docling pulls in PyTorch and model runtimes. `%TEMP%` is not a stable
    installation location; the default installer target is used here.
    """
    if sys.platform == "win32":
        local = os.environ.get("LOCALAPPDATA")
        return (
            [Path(local) / "Lore" / "docling-venv" / "Scripts" / "python.exe"]
            if local
            else []
        )
    if sys.platform == "darwin":
        return [
            Path.home()
            / "Library"
            / "Application Support"
            / "Lore"
            / "docling-venv"
            / "bin"
            / "python"
        ]
    data = os.environ.get("XDG_DATA_HOME")
    return [
        (Path(data) if data else Path.home() / ".local" / "share")
        / "lore"
        / "docling-venv"
        / "bin"
        / "python"
    ]


def invalid_configured_python() -> str | None:
    """Return the configured LORE_DOCLING_PYTHON path when it does not exist."""
    value = os.environ.get("LORE_DOCLING_PYTHON")
    if not value:
        return None
    path = Path(value).expanduser()
    return None if path.is_file() else str(path)


def external_python() -> str | None:
    value = os.environ.get("LORE_DOCLING_PYTHON")
    if value:
        path = Path(value).expanduser()
        return str(path) if path.is_file() else None
    for path in default_python_candidates():
        if path.is_file():
            return str(path)
    return None


def interpreter() -> str:
    return external_python() or sys.executable


_DOCLING_IMPORT_CACHE: dict[tuple[str, int, int], bool] = {}


def _external_python_has_docling(python: str) -> bool:
    """Verify the external interpreter can actually import Docling.

    A broken/partial virtualenv still has a python.exe; treating it as
    available makes `auto` pick Docling and then fail every extraction. Cache
    the probe by interpreter path, size and mtime so repeated doctor/extract
    calls do not spawn a Python process every time.
    """
    try:
        stat = Path(python).stat()
        key = (python, stat.st_size, stat.st_mtime_ns)
    except OSError:
        return False
    cached = _DOCLING_IMPORT_CACHE.get(key)
    if cached is not None:
        return cached
    try:
        win_kwargs = (
            {"creationflags": subprocess.CREATE_NO_WINDOW}
            if os.name == "nt" and hasattr(subprocess, "CREATE_NO_WINDOW")
            else {}
        )
        completed = subprocess.run(
            [python, "-c", "import docling"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
            check=False,
            **win_kwargs,
        )
        ok = completed.returncode == 0
    except Exception:
        ok = False
    _DOCLING_IMPORT_CACHE[key] = ok
    return ok


def available() -> bool:
    if invalid_configured_python() is not None:
        return False
    if external := external_python():
        return _external_python_has_docling(external)
    from importlib.util import find_spec

    try:
        return find_spec("docling") is not None
    except (ImportError, ValueError):
        return False


def version() -> str | None:
    """Docling version, or "external" when a separate interpreter provides it."""
    if not available():
        return None
    if external_python():
        return "external"
    try:
        import docling
    except ImportError:
        return None
    return str(getattr(docling, "__version__", "unknown"))


def _environment(args) -> dict[str, str]:
    env = os.environ.copy()
    env["PYTHONPATH"] = os.pathsep.join(
        [str(sidecar_dir()), env.get("PYTHONPATH", "")]
    ).rstrip(os.pathsep)
    env["PYTHONUNBUFFERED"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    # High-resolution DSLR/phone textbook spreads expand past docling-core's
    # 20 MiB default base64/PIL image budget when encoded as PNG.
    env.setdefault("DOCLINGCORE_MAX_IMAGE_DECODED_SIZE", str(256 * 1024 * 1024))
    tessdata = getattr(args, "tessdata", None)
    if tessdata:
        # Always pass configured tessdata so any Tesseract invocation (including
        # diagnostics/probing) can find the bundled deu/eng language files.
        env["TESSDATA_PREFIX"] = str(tessdata)
    return env


def collect(
    args,
    pdf: Path,
    first_page: int | None,
    last_page: int | None,
    on_progress: Callable[[int, int], None] | None = None,
    on_heartbeat: Callable[[], None] | None = None,
    log: Callable[[str], None] | None = None,
) -> dict:
    """Run Docling and return {"tool": str, "pages": [...]}.

    Raises RuntimeError with the worker's stderr tail when conversion fails.
    """
    missing = invalid_configured_python()
    if missing is not None:
        raise RuntimeError(
            f"Configured LORE_DOCLING_PYTHON interpreter does not exist: {missing}"
        )
    with tempfile.TemporaryDirectory(prefix="lore-docling-") as folder:
        payload_path = Path(folder) / "blocks.json"
        source_pdf = pdf
        orientation_pdf = getattr(args, "orientation_pdf", None)
        if orientation_pdf and Path(orientation_pdf).is_file():
            source_pdf = Path(orientation_pdf)
            rotation_spec = getattr(args, "orientation_rotations", "") or ""
            if log is not None:
                log(
                    "passing rotated PDF to Docling for "
                    + orientation.format_rotations(
                        orientation.parse_rotations(rotation_spec)
                    )
                )
        interp = interpreter()
        command = [
            interp,
            "-m",
            WORKER,
            "--source",
            str(source_pdf),
            "--device",
            getattr(args, "device", "auto"),
            "--table-mode",
            getattr(args, "table_mode", "accurate"),
            "--batch-pages",
            str(getattr(args, "docling_batch", 32)),
            "--ocr-engine",
            getattr(args, "ocr_engine", "auto"),
            "--ocr-language",
            getattr(args, "ocr_language", "deu+eng"),
            "--out",
            str(payload_path),
        ]
        if first_page is not None:
            command.extend(["--first-page", str(first_page)])
        if last_page is not None:
            command.extend(["--last-page", str(last_page)])
        if getattr(args, "material_out", None):
            command.extend(
                [
                    "--material-out",
                    str(args.material_out),
                    "--max-pages",
                    str(args.max_pages),
                    "--max-figures",
                    str(args.max_figures),
                ]
            )
            if args.page_images:
                command.append("--render-pages")
            if args.figures:
                command.append("--include-figures")
        if not getattr(args, "ocr", True):
            command.append("--no-ocr")
        elif getattr(args, "force_ocr", False):
            command.append("--force-ocr")
        tesseract = getattr(args, "tesseract", None)
        if tesseract:
            command.extend(["--tesseract", str(tesseract)])
        tessdata = getattr(args, "tessdata", None)
        if tessdata:
            command.extend(["--tessdata", str(tessdata)])

        win_kwargs = (
            {"creationflags": subprocess.CREATE_NO_WINDOW}
            if os.name == "nt" and hasattr(subprocess, "CREATE_NO_WINDOW")
            else {}
        )
        base_env = _environment(args)

        if (
            pdf.suffix.lower() == ".pdf"
            and getattr(args, "material_out", None) is None
            and docling_daemon.daemon_enabled()
        ):
            try:
                return docling_daemon.collect_via_daemon(
                    interpreter=interp,
                    env=base_env,
                    args=args,
                    pdf=source_pdf,
                    out_path=payload_path,
                    first_page=first_page,
                    last_page=last_page,
                    on_progress=on_progress,
                    on_heartbeat=on_heartbeat,
                    log=log,
                )
            except docling_daemon.DaemonCudaError:
                if log is not None:
                    log(
                        "Docling daemon RapidOCR GPU failure; retrying in a "
                        "one-shot worker with CPU OCR"
                    )
                base_env = base_env.copy()
                base_env["LORE_DOCLING_OCR_CPU"] = "1"
            except docling_daemon.DaemonUnavailable:
                pass
            except docling_daemon.DaemonError as error:
                if log is not None:
                    log(
                        "Docling daemon conversion failed; retrying in a "
                        f"one-shot worker: {error}"
                    )
            except Exception as error:  # noqa: BLE001 - daemon is an optimization
                if log is not None:
                    log(
                        "Docling daemon client failed; retrying in a "
                        f"one-shot worker: {error}"
                    )

        def run_worker(env: dict[str, str]) -> tuple[int, list[str]]:
            process = subprocess.Popen(
                command,
                cwd=str(sidecar_dir()),
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                errors="replace",
                **win_kwargs,
            )
            tail: list[str] = []
            assert process.stderr is not None
            try:
                for line in process.stderr:
                    line = line.rstrip("\r\n")
                    if not line:
                        continue
                    if line == "lore-heartbeat":
                        if on_heartbeat is not None:
                            on_heartbeat()
                        continue
                    if line.startswith("lore-progress "):
                        try:
                            _, done, total = line.split(maxsplit=2)
                            done = int(done)
                            total = int(total)
                            if done > 0 and total > 0 and on_progress is not None:
                                on_progress(done, total)
                        except ValueError:
                            pass
                        continue
                    tail.append(line)
                    if len(tail) > 40:
                        tail.pop(0)
                    if log is not None:
                        log(line)

                code = process.wait()
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()
            return code, tail

        already_cpu = base_env.get("LORE_DOCLING_OCR_CPU", "").strip().lower() in {
            "1",
            "true",
            "yes",
            "on",
        }
        for attempt in range(2):
            env = base_env.copy()
            if attempt == 1:
                env["LORE_DOCLING_OCR_CPU"] = "1"
            code, tail = run_worker(env)
            if code == 0:
                return json.loads(payload_path.read_text(encoding="utf-8"))
            detail = " | ".join(tail[-8:]) or f"exit code {code}"
            lower = "\n".join(tail).lower()
            cuda_ocr_failure = (
                "cuda failure" in lower
                or "cudnn failure" in lower
                or ("onnxruntimeerror" in lower and "cuda" in lower)
            ) and ("rapidocr" in lower or "cuda" in lower or "onnxruntime" in lower)
            if (
                attempt == 0
                and getattr(args, "ocr", True)
                and not already_cpu
                and cuda_ocr_failure
            ):
                if log is not None:
                    log("Docling RapidOCR GPU failure; retrying with CPU OCR")
                continue
            raise RuntimeError(f"Docling worker failed: {detail}")
        raise RuntimeError("Docling worker failed")
