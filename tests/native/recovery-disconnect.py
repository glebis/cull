"""Run a real local MCP disconnect against the packaged macOS smoke app."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import socket
import sqlite3
import stat
import subprocess
import sys
import tempfile
import time

BUNDLE = "com.glebkalinin.cull.interaction-smoke"
APPLY = "apply_folder_recovery"
UNDO = "undo_folder_recovery"
PREVIEW = "preview_folder_recovery"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


class Client:
    def __init__(self, stream):
        self.stream = stream
        self.seq = 0
        self.send("initialize", {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "recovery-disconnect", "version": "1"},
        })
        self.write({"method": "notifications/initialized"})
        names = {t["name"] for t in self.send("tools/list", {})["tools"]}
        require({APPLY, UNDO, PREVIEW, "recovery_folders"} <= names, "Missing recovery tools")

    def write(self, obj):
        self.stream.sendall((json.dumps({"jsonrpc": "2.0", **obj}) + "\n").encode())

    def send(self, method, params, reply=True):
        self.seq += 1
        self.write({"id": self.seq, "method": method, "params": params})
        if not reply:
            return
        buf = b""
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            chunk = self.stream.recv(65536)
            require(chunk, "Unexpected socket EOF")
            buf += chunk
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                msg = json.loads(line)
                if msg.get("id") == self.seq:
                    require("result" in msg, str(msg))
                    return msg["result"]
        raise TimeoutError(method)

    def call(self, name, args):
        return self.send("tools/call", {"name": name, "arguments": args})["structuredContent"]


def catalog(data):
    db = data / "cull.db"
    require(db.resolve() == db and db.stat().st_nlink == 1, "Unexpected catalog path")
    conn = sqlite3.connect(db.as_uri() + "?mode=ro", uri=True, timeout=2)
    try:
        conn.execute("BEGIN")
        link = conn.execute("""
            SELECT source_id, relative_path, missing_at IS NOT NULL
            FROM referenced_files r JOIN image_files f ON r.image_file_id=f.id
            WHERE f.id='file_sunrise'
        """).fetchone()
        records = conn.execute("SELECT id, seq, action_type FROM undo_records").fetchall()
        cursor = conn.execute("SELECT next_redo FROM undo_position WHERE singleton=1").fetchone()[0]
        audit = conn.execute("""
            SELECT tool_name, result_status, params_json IS NULL FROM mcp_audit_log
            WHERE tool_name IN (?,?) ORDER BY rowid
        """, (APPLY, UNDO)).fetchall()
        return link, records, cursor, audit
    finally:
        conn.close()


def photos(data):
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
            for p in (data / "archive/found").glob("*.jpg")}


def matches(ui, events):
    applied = events == 1
    cells = ["anchor.jpg", "sunrise.jpg"] if applied else ["anchor.jpg"]
    rows = ui.get("rows", [])
    history = (len(rows) == 1 and "sunrise.jpg" in rows[0]) if applied else not rows
    return (ui.get("events") == events and ui.get("mounted") and ui.get("scope") == "new"
            and ui.get("cells") == cells and history
            and ui.get("disabled") is (not applied)
            and ui.get("empty") is (not applied))


def exercise(home, app, log):
    data = home / "Library/Application Support" / BUNDLE
    endpoint = data / "mcp.sock"

    def lines():
        require(app.poll() is None, f"Smoke app exited with {app.returncode}")
        # Ignore the last line until stderr has finished writing the JSON.
        return log.read_text(errors="replace").split("\n")[:-1]

    def wait(label, check, seconds=10):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if check():
                return
            time.sleep(.04)
        raise TimeoutError(label)

    def rendered(events):
        for line in reversed(lines()):
            if line.startswith("RECOVERY_UI "):
                return matches(json.loads(line.split(" ", 1)[1]), events)
        return False

    wait("initial grid and History", lambda: endpoint.is_socket() and rendered(0), 45)
    require(endpoint.resolve() == endpoint and stat.S_IMODE(endpoint.stat().st_mode) == 0o600
            and endpoint.stat().st_uid == os.getuid(), "Unexpected MCP socket")
    # Both thumbnails are seeded. Wait for the real offline monitor to evict one.
    preview = data / "thumbnails/sunrise.jpg"
    wait("offline cache eviction", lambda: not preview.exists())
    original = photos(data)
    require(set(original) == {"anchor.jpg", "sunrise.jpg"}, "Missing fixtures")
    old = ("old", "shoot/sunrise.jpg", 1)
    new = ("new", "found/sunrise.jpg", 0)
    require(catalog(data) == (old, [], None, []), "Unexpected initial state")

    for index, (phase, tool) in enumerate([("apply", APPLY), ("undo", UNDO)], 1):
        before = catalog(data)
        with socket.socket(socket.AF_UNIX) as stream:
            stream.settimeout(8)
            stream.connect(str(endpoint))
            client = Client(stream)
            if tool == APPLY:
                sources = client.call("recovery_folders", {})["sources"]
                require(any(s["source_id"] == "new" and s["can_receive"] for s in sources),
                        "Destination unavailable")
                plan = client.call(PREVIEW, {"from": "old", "folder": "shoot",
                                             "to": "new", "destination": "found"})
                require(plan["verified"] == ["file_sunrise"] and plan["plan"]
                        and not plan["missing"] and not plan["conflict"], "Incorrect preview")
                args = {"plan": plan["plan"], "confirm": True}
            else:
                args = {"record_id": before[1][0][0], "confirm": True}
            client.send("tools/call", {"name": tool, "arguments": args}, reply=False)
            marker = "RECOVERY_WAIT " + phase
            wait(marker, lambda: marker in lines())
            stream.shutdown(socket.SHUT_RDWR)

        wait("server read EOF", lambda: "RECOVERY_EOF" in lines()[lines().index(marker)+1:], 5)
        require(catalog(data) == before and rendered(index - 1), "Changed before COMMIT")
        (home / (phase + ".go")).touch(exist_ok=False)
        wait(phase + " grid and History refresh", lambda: rendered(index))
        expected = before[3] + [(tool, "ok", 1)]
        wait(phase + " audit", lambda: catalog(data)[3] == expected, 3)
        # Catch a second, late event without driving another UI update.
        time.sleep(.35)
        require(rendered(index), "Duplicate event or stale UI after " + phase)
        link, records, cursor, audit = catalog(data)
        require(len(records) == 1 and records[0][2] == "locate_folder", "Unexpected journal")
        if tool == APPLY:
            require(link == new and cursor is None, "Apply did not reconnect")
            require(preview.is_file(), "Missing repaired JPEG cache")
        else:
            require(link == old and records == before[1] and cursor == records[0][1],
                    "Undo did not restore the original mapping and redo cursor")
        require(audit == expected, "Missing or duplicate status-only audit")
        require(photos(data) == original, "Originals changed")
        print(f"PASS {phase} disconnected before commit, same grid and History refreshed", flush=True)


def main(binary):
    binary = binary.resolve(strict=True)
    with (binary.parents[1] / "Info.plist").open("rb") as f:
        info = plistlib.load(f)
    require(info["CFBundleIdentifier"] == BUNDLE and binary.name == info["CFBundleExecutable"]
            and binary.parent.name == "MacOS", "Use the packaged smoke app only")
    with tempfile.TemporaryDirectory(prefix="rd-", dir="/private/tmp") as tmp:
        home = Path(tmp)
        for folder in ("Library/Application Support", "Downloads", "tmp"):
            (home / folder).mkdir(parents=True)
        env = dict(os.environ, HOME=tmp, CFFIXED_USER_HOME=tmp, TMPDIR=tmp + "/tmp/",
                   CULL_NATIVE_SMOKE_ACTIVE="1", CULL_RECOVERY_DISCONNECT="1")
        log = home / "app.log"
        with log.open("xb") as out:
            app = subprocess.Popen([binary], env=env, cwd=home, stdout=out, stderr=out)
            try:
                exercise(home, app, log)
            except Exception:
                print(log.read_text(errors="replace")[-4000:], file=sys.stderr)
                raise
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=8)
                    except subprocess.TimeoutExpired:
                        app.kill()
                        app.wait()


if __name__ == "__main__":
    main(Path(sys.argv[1]))
