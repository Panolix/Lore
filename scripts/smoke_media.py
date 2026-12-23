"""Check actual CLI/MCP source-media delivery with an independent stdio client.

Default: build a model-free, synthetic knowledge/graphic-only fixture. --vault
instead checks an already-extracted fixture read-only (e.g. native format samples).
Requires a new/empty output folder. No real settings or model selection is changed.
"""
import argparse
import base64
import hashlib
import json
import os
import queue
import struct
import subprocess
import threading
import zlib
from pathlib import Path


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding="utf-8")


def fixture_png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    pixels = b"".join(b"\0" + bytes([30, 100, 180]) * 16 for _ in range(12))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 12, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b"")


def seed_fixture(vault):
    # Only the disposable synthetic fixture opts into MCP. A supplied vault
    # keeps its existing settings, including a disabled server.
    vault.mkdir(parents=True, exist_ok=False)
    (vault / "lore.toml").write_text("version = 2\nmcp_enabled = true\n", encoding="utf-8")
    for slug, source in [("water-cycle", "source.docx"), ("graphic-only", "source.png")]:
        root = vault / "books" / slug
        write_json(root / "book.json", {"schema_version": 1, "slug": slug, "title": slug,
            "source_file": source, "subject": "Geography", "grade": 7, "language": "en", "page_count": 1})
        write_json(root / "meta.json", {"page_labels": [{"page": 1}]})
        (root / "figures").mkdir()
        (root / "figures" / "diagram.png").write_bytes(fixture_png())
        write_json(root / "figures.json", [{"figure_id": "p0001-f01", "page": 1,
            "path": "figures/diagram.png", "source_ref": "#/pictures/0", "caption_refs": ["#/texts/1"]}])
        if slug == "graphic-only":
            (root / "pages").mkdir()
            (root / "pages" / "page-0001.png").write_bytes(fixture_png())
            (root / source).write_bytes(fixture_png())
            continue
        rows = [
            {"block_id": "title", "page": 1, "type": "heading", "heading": True, "level": 1, "text": "The water cycle"},
            {"block_id": "body", "page": 1, "text": "Evaporation, condensation and precipitation move water through the water cycle."},
            {"block_id": "table", "page": 1, "type": "table", "source_ref": "#/tables/0",
             "text": "| Stage | Process |\n| --- | --- |\n| Evaporation | Water becomes vapour |",
             "table_data": {"num_rows": 2, "num_cols": 2, "table_cells": [{"text": "Evaporation", "col_span": 1, "row_span": 1}]}},
            {"block_id": "caption", "page": 1, "text": "Water cycle diagram for background knowledge.", "source_ref": "#/texts/1"},
        ]
        (root / "blocks.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows), encoding="utf-8")
        (root / "book.md").write_text("<!-- lore:page 1 -->\n" + "\n\n".join(row["text"] for row in rows), encoding="utf-8")


def master_hashes(vault):
    return {str(path.relative_to(vault)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in vault.rglob("*") if path.is_file() and ".lore" not in path.relative_to(vault).parts}


class Client:
    def __init__(self, executable, vault, env, out):
        self.log = (out / "mcp-stderr.log").open("w", encoding="utf-8")
        self.process = subprocess.Popen([str(executable), "--vault", str(vault), "serve"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log,
            text=True, encoding="utf-8", env=env)
        self.messages = queue.Queue()
        self.transcript = []
        self.request_id = 0
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        try:
            for line in self.process.stdout:
                self.messages.put(json.loads(line))
        except Exception as error:
            self.messages.put(error)
        finally:
            self.messages.put(EOFError("MCP stdout closed"))

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.request_id += 1
        self.send({"jsonrpc": "2.0", "id": self.request_id, "method": method, "params": params})
        while True:
            message = self.messages.get(timeout=30)
            if isinstance(message, Exception):
                raise message
            self.transcript.append(message)
            if message.get("id") == self.request_id:
                if "error" in message:
                    raise RuntimeError(message["error"])
                return message["result"]

    def tool(self, name, arguments):
        result = self.request("tools/call", {"name": name, "arguments": arguments})
        if result.get("isError"):
            raise RuntimeError(result)
        metadata = json.loads(next(block["text"] for block in result["content"] if block["type"] == "text"))
        return metadata, result["content"]

    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait(timeout=10)
        self.reader.join(timeout=5)
        self.process.stdout.close()
        self.log.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--vault", type=Path)
    parser.add_argument("--query", default="cycle")
    args = parser.parse_args()
    out = args.out.resolve()
    if out.exists() and any(out.iterdir()):
        parser.error("output folder must be new or empty")
    out.mkdir(parents=True, exist_ok=True)
    executable = args.exe.resolve(strict=True)
    vault = args.vault.resolve(strict=True) if args.vault else out / "vault"
    env = {**os.environ, "APPDATA": str(out / "settings"), "PYTHONIOENCODING": "utf-8"}

    def cli(*arguments):
        result = subprocess.run([str(executable), "--vault", str(vault), *arguments], env=env,
            text=True, encoding="utf-8", capture_output=True, timeout=60, check=True)
        return result.stdout

    if not args.vault:
        seed_fixture(vault)
        cli("rescan")
    before = master_hashes(vault)
    report = {"scope": "source-media protocol/byte-integrity smoke, not visual understanding or lesson quality",
        "materials": 0, "images": 0, "tables": 0, "units_with_context": 0}
    client = Client(executable, vault, env, out)
    try:
        client.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "lore-media-smoke", "version": "1"}})
        client.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        tools = client.request("tools/list", {})["tools"]
        assert {"list_media", "get_media", "get_figure"}.issubset({tool["name"] for tool in tools})
        books, _ = client.tool("list_materials", {})
        for book in books["books"]:
            slug = book["slug"]
            report["materials"] += 1
            offset = 0
            while True:
                listing, _ = client.tool("list_media", {"book": slug, "offset": offset, "limit": 2})
                for item in listing["items"]:
                    payload, contents = client.tool("get_media", {"book": slug, "media_id": item["media_id"]})
                    assert payload["source_location"] == item["source_location"]
                    direct = json.loads(cli("media", slug, "--id", item["media_id"], "--json"))
                    images = [block for block in contents if block["type"] == "image"]
                    if item["kind"] == "table":
                        assert not images and payload["text"]
                        assert direct["table_data"] == payload["table_data"]
                        report["tables"] += 1
                    else:
                        assert len(images) == 1
                        data = base64.b64decode(images[0]["data"], validate=True)
                        assert data == (vault / "books" / slug / payload["path"]).read_bytes()
                        assert data == base64.b64decode(direct["image"]["data"], validate=True)
                        assert hashlib.sha256(data).hexdigest() == payload["sha256"]
                        assert images[0]["mimeType"] in {"image/png", "image/jpeg"}
                        received = out / "received"
                        received.mkdir(exist_ok=True)
                        (received / f"{slug}-{report['images']}.png").write_bytes(data)
                        report["images"] += 1
                if listing["next_offset"] is None:
                    break
                offset = listing["next_offset"]
        hits, _ = client.tool("search", {"query": args.query})
        assert hits["count"] > 0
        for hit in hits["results"]:
            unit, _ = client.tool("get_unit", {"chunk_id": hit["chunk_id"]})
            assert unit["text"] and unit["source_location"] == hit["source_location"]
            if unit["media"]["items"]:
                report["units_with_context"] += 1
        assert report["images"] and report["units_with_context"]
        missing = client.request("tools/call", {"name": "get_media", "arguments": {"book": books["books"][0]["slug"], "media_id": "missing"}})
        assert missing["isError"]
    finally:
        client.close()
        write_json(out / "mcp-transcript.json", client.transcript)
    assert master_hashes(vault) == before, "read-only source access changed master files"
    report["master_files_unchanged"] = True
    write_json(out / "report.json", report)
    print(json.dumps(report, indent=2))
    print(out)


if __name__ == "__main__":
    main()
