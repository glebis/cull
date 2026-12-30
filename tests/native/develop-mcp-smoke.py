#!/usr/bin/env python3
"""Test an already-running, isolated macOS QA copy through Cull --mcp-stdio.

The application must use an empty private HOME created under /private/tmp.
This creates a synthetic JPEG in that disposable library. Requires Pillow
in the test environment. It never selects a user photograph or the real HOME.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import select
import sqlite3
import subprocess
import sys
import time
import tempfile

from PIL import Image


NAMES = {
    "get_develop_recipe", "apply_develop_edits", "undo_develop_edit",
    "export_develop_batch", "preview_capture_one_session",
    "import_capture_one_session", "get_capture_one_draft",
    "apply_capture_one_edits", "export_saved_capture_one_draft",
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def fingerprint(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def verify_home(home):
    require(sys.platform == "darwin", "Use a macOS test machine")
    require(home.resolve() == home and home.parent == Path("/private/tmp")
            and home != Path.home().resolve()
            and home.stat().st_uid == os.getuid() and not home.stat().st_mode & 0o077,
            "Need a different, private scratch HOME directly under /private/tmp")
    data = home / "Library/Application Support/com.glebkalinin.cull"
    db, sock = data / "cull.db", data / "mcp.sock"
    for file in [db, sock, home / "Downloads"]:
        require(file.resolve() == file and file.stat().st_uid == os.getuid(),
                "Unexpected path or owner in test environment")
    require(sock.is_socket() and sock.stat().st_mode & 0o777 == 0o600,
            "Start the disposable QA app first")
    require(db.is_file() and db.stat().st_nlink == 1, "Expected a disposable database")
    with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as conn:
        require(conn.execute("SELECT count(*) FROM images").fetchone() == (0,),
                "The library is already in use")
    require(not any((home / "Downloads").iterdir()), "Use empty test Downloads")
    return db


class Client:
    def __init__(self, p):
        self.p = p
        self.calls = 0
        self.rpc("initialize", {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "develop-native-smoke", "version": "1"},
        })
        self.send({"method": "notifications/initialized"})
        names = {t["name"] for t in self.rpc("tools/list", {})["tools"]}
        require(NAMES <= names, f"Missing tools {NAMES - names}")

    def send(self, message):
        self.p.stdin.write((json.dumps({"jsonrpc": "2.0", **message}) + "\n").encode())
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.calls += 1
        self.send({"id": self.calls, "method": method, "params": params})
        deadline = time.monotonic() + 60
        while select.select([self.p.stdout], [], [], max(0, deadline - time.monotonic()))[0]:
            line = self.p.stdout.readline()
            require(line, "Bridge closed")
            answer = json.loads(line)
            if answer.get("id") == self.calls:
                require("result" in answer, str(answer))
                return answer["result"]
        raise TimeoutError(method)

    def call(self, tool, params, failure=None):
        result = self.rpc("tools/call", {"name": tool, "arguments": params})
        text = result["content"][0]["text"]
        if failure is not None:
            require(result.get("isError") and failure.lower() in text.lower(), text)
            return text
        require(not result.get("isError"), text)
        return json.loads(text)


def exercise(client, home, db):
    temp = Path(tempfile.mkdtemp(dir=home, prefix="generated-"))
    source = temp / "spectrum.jpg"
    pixels = Image.new("RGB", (320, 240))
    pixels.putdata([(x * 255 // 319, y * 255 // 239, 128)
                    for y in range(240) for x in range(320)])
    profile = Path("/System/Library/ColorSync/Profiles/sRGB Profile.icc").read_bytes()
    with source.open("xb") as out:
        pixels.save(out, "JPEG", quality=99, icc_profile=profile)
    digest = fingerprint(source)
    receipt = client.call("import_files", {"file_paths": [str(source)]})
    require(receipt["imported"] == 1 and len(receipt["image_ids"]) == 1, str(receipt))
    item = {"image_id": receipt["image_ids"][0]}
    with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as conn:
        require(conn.execute("SELECT id FROM images").fetchall() == [(item["image_id"],)],
                "Check isolated library binding")
    original = client.call("get_develop_recipe", item)
    old = {**item, "revision": original["revision"]}
    require(original["source"] == "jpeg" and not original["saved"], "Expected a new JPEG")
    for patch in [{"fuji_look": "as_shot"}, {"negative": {"mode": "mono"}}]:
        client.call("apply_develop_edits", {**old, "patch": patch, "commit": True}, "RAW-only")
    client.call("apply_develop_edits", {
        **old, "patch": {"cube": {"text": "incomplete", "label": "Bad.cube"}}, "commit": True,
    }, "")
    cube = "LUT_3D_SIZE 2\n" + "\n".join(f"{(i >> 2) & 1} {(i >> 1) & 1} {i & 1}"
                                           for i in range(8))
    patch = {
        "turns": 1, "angle": 0, "crop": [10, 5, 10, 5],
        "cube": {"label": "Swap.cube", "text": cube},
        "curves": [{"channel": "luma", "points": [[0, 0], [98, 100], [255, 255]]}],
        "retouch": {"heals": [{"from": [19000, 22000], "to": [24000, 23000],
                               "radius": 200, "mix": 70}]},
    }
    dry = client.call("apply_develop_edits", {**old, "patch": patch, "commit": False})
    require(dry["revision"] == old["revision"] and not dry["committed"], "Dry run mutated state")
    new = client.call("apply_develop_edits", {**old, "patch": patch, "commit": True})
    saved = {**item, "revision": new["revision"]}
    require(new["committed"] and new["recipe"] == dry["recipe"]
            and cube not in json.dumps(new), "Unexpected grade")
    client.call("apply_develop_edits", {**old, "patch": {"angle": 3}, "commit": True}, "Revision")
    require(client.call("undo_develop_edit", saved)["revision"] == old["revision"], "Undo")
    require(client.call("undo_develop_edit", old)["revision"] == saved["revision"], "Redo")

    params = {**saved, "renderer": "jpeg", "folder": "Proof"}
    first = {"name": "Edited", "format": "jpg", "preset": "full", "quality": 97}
    square = {"name": "Page", "format": "jpg", "preset": "square", "upscale": True}
    export = "export_develop_batch"
    client.call(export, {**params, "outputs": [{**first, "format": "tif", "quality": None}]},
                "JPEG output")
    client.call(export, {**params, "outputs": [first, first]}, "repeated")
    shown = client.call(export, {**params, "outputs": [first, square]})["outputs"]
    require(len(shown) == 2, "Incomplete batch")
    for row, size in zip(shown, [(192, 288), (1080, 1080)]):
        path = Path(row["path"])
        require(path.parent == home / "Downloads/Proof", "Unexpected folder")
        with Image.open(path) as picture:
            require(picture.size == size and picture.info["icc_profile"] == profile, "Size or ICC")
            if size == (192, 288):
                r, g, b = picture.getpixel((96, 40))
                require(abs(r - 128) < 8 and abs(g - 128) < 8 and b < 61, "LUT or orientation")
    first_file = Path(shown[0]["path"])
    exported_hash = fingerprint(first_file)
    client.call(export, {**params, "outputs": [first]}, "taken")
    require(fingerprint(first_file) == exported_hash, "Collision changed the file")
    # A valid second canvas can still fail at render time. The first file's
    # receipt must remain visible and its path must never be reused.
    ok = {**first, "name": "Complete"}
    too_big = {**square, "name": "Too large", "upscale": False}
    failed = client.call(export, {**params, "outputs": [ok, too_big]}, "Completed")
    require("Complete.jpg" in failed and (first_file.parent / "Complete.jpg").is_file()
            and not (first_file.parent / "Too large.jpg").exists(), "Wrong partial receipt")
    require(fingerprint(source) == digest and not source.with_suffix(".xmp").exists(),
            "Original or sidecar changed")
    # Replace only the freshly generated test file, keeping it recoverable.
    source.rename(temp / "preserved.jpg")
    with source.open("xb") as out:
        altered = bytearray((temp / "preserved.jpg").read_bytes())
        altered[-4] ^= 1
        out.write(altered)
    client.call("get_develop_recipe", item, "changed")
    client.call("apply_develop_edits", {**saved, "patch": {"angle": 2}, "commit": True}, "changed")
    with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as conn:
        entries = conn.execute("SELECT tool_name, params_json FROM mcp_audit_log").fetchall()
        private = [params for name, params in entries if name in NAMES]
        require(private and all(v is None for v in private), "Recipe leaked into audit")
    print(json.dumps({"tools": len(NAMES), "requests": client.calls, "revision": saved["revision"],
                      "files": [Path(o["path"]).name for o in shown], "verified": True}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--home", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    library = verify_home(args.home)
    env = dict(os.environ, HOME=str(args.home), CFFIXED_USER_HOME=str(args.home))
    with subprocess.Popen([str(args.binary), "--mcp-stdio"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, env=env, bufsize=0) as proc:
        try:
            exercise(Client(proc), args.home, library)
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=6)
            except subprocess.TimeoutExpired:
                proc.terminate()
