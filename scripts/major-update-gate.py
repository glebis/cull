#!/usr/bin/env python3
"""Major-update qualification, separate from the publishing workflow.

Run only on a disposable macOS QA login. Native smoke uses its private bundle,
HOME and image fixtures. A clean source SHA is not, by itself, release approval.
"""
import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import platform
import socket
import subprocess
import sys
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
SCHEMA = "cull.major-update.v1"
AUTOMATED = (
    ("release-preflight", ("npm", "run", "preflight", "--", "release")),
    ("issue-contract", ("npm", "run", "lint:issues")),
    ("site-check", ("npm", "--prefix", "site", "run", "check")),
    ("site-tests", ("npm", "--prefix", "site", "test", "--", "--run")),
    ("site-build", ("npm", "--prefix", "site", "run", "build")),
    ("browser-smoke", ("python3", "tests/e2e/smoke.py")),
    ("browser-develop-drags", ("python3", "tests/e2e/develop_drags.py")),
    ("browser-develop-toolbar", ("python3", "tests/e2e/develop_toolbar.py")),
    ("browser-develop-zoom", ("python3", "tests/e2e/develop_zoom.py")),
    ("browser-photo-targeting", ("python3", "tests/e2e/photo_targeting.py")),
    ("browser-recent-titles", ("python3", "tests/e2e/recent_titles.py")),
    ("browser-clipboard-control", ("python3", "tests/e2e/clipboard_control.py")),
    ("browser-file-export", ("python3", "tests/e2e/file_export.py")),
    ("browser-proof-export", ("python3", "tests/e2e/proof_export.py")),
    ("packaged-native-smoke", ("bash", "tests/native/run-packaged-interaction-smoke.sh")),
)
MANUAL = (
    "native-import-and-recovery", "native-curation-and-search", "native-raw-develop-export",
    "native-physical-input", "native-today-clipboard-cloud", "native-cli-mcp-parity",
    "native-large-library", "signed-release-install-update",
)


def now():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def candidate():
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ValueError("Qualification requires a clean committed checkout.")
    return {"sha": git("rev-parse", "HEAD"),
            "version": json.loads((ROOT / "package.json").read_text())["version"]}


def environment(out, browser):
    # Remove inherited flags that skip tests, select an existing server/profile,
    # alter smoke scope, or allow writing through to a shared build directory.
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("CULL_", "TAURI_", "VITE_"))
           and k not in ("CARGO_TARGET_DIR", "CFFIXED_USER_HOME", "U", "PYTHONOPTIMIZE")}
    env.update(CI="true", CARGO_TARGET_DIR=str(ROOT / "src-tauri/target"),
               CULL_E2E_BROWSER=str(browser), CULL_E2E_SHOTS=str(out / "browser-shots"),
               CULL_PROOF=str(out / "browser-shots"),
               CULL_NATIVE_SMOKE_SHOTS=str(out / "native-shots"),
               PYTHONDONTWRITEBYTECODE="1")
    return env


def safe_artifact(base, rel):
    if not isinstance(rel, str) or not rel or Path(rel).is_absolute():
        raise ValueError("Evidence must be a relative file inside the run directory")
    path = base / rel
    # Reject symlinks, including those beneath the evidence directory.
    if any(part == ".." for part in Path(rel).parts) or path.resolve() != path.absolute():
        raise ValueError(f"Unsafe evidence path: {rel}")
    if not path.is_file() or path.stat().st_size == 0:
        raise ValueError(f"Missing/empty evidence: {rel}")
    return path


def write_json(path, record):
    temporary = path.with_suffix(".tmp")
    with temporary.open("x") as stream:
        json.dump(record, stream, indent=2)
        stream.write("\n")
    temporary.replace(path)


def run_command(out, env, step):
    name, argv = step
    log = out / (name + ".log")
    started = now()
    print(f"[major-update] {name}", flush=True)
    with log.open("xb") as stream:
        stream.write(("$ " + " ".join(argv) + "\n").encode())
        stream.flush()
        try:
            result = subprocess.run(argv, cwd=ROOT, env=env, stdout=stream, stderr=subprocess.STDOUT)
            code = result.returncode
        except OSError as exc:
            stream.write((str(exc) + "\n").encode())
            code = 127
    return {"id": name, "command": list(argv), "started": started, "finished": now(),
            "exit_code": code, "status": "passed" if code == 0 else "failed",
            "log": log.name, "sha256": sha256(log)}


def browser_steps(out, env, report, checkpoint):
    # Choose a fresh loopback port and reject any server not started by this run.
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    url = f"http://127.0.0.1:{port}"
    env = {**env, "CULL_E2E_MOCK": "1", "CULL_E2E_URL": url}
    (out / "browser-shots").mkdir()
    with (out / "vite.log").open("xb") as log:
        proc = subprocess.Popen(["node", "node_modules/vite/bin/vite.js", "dev",
                                 "--host", "127.0.0.1", "--port", str(port), "--strictPort"],
                                cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 40
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    raise RuntimeError("Owned browser fixture server exited")
                try:
                    with urllib.request.urlopen(url, timeout=1) as response:
                        if response.status == 200:
                            break
                except OSError:
                    pass
                time.sleep(.25)
            else:
                raise RuntimeError("Browser fixture server did not start")
            for step in (s for s in AUTOMATED if s[0].startswith("browser-")):
                if proc.poll() is not None:
                    raise RuntimeError("Owned browser fixture server exited")
                report["automated"].append(run_command(out, env, step))
                checkpoint()
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def run(args):
    if platform.system() != "Darwin" or not args.isolated_mac:
        raise ValueError("Run on a disposable logged-in macOS QA account with --isolated-mac.")
    browser = Path(args.browser).expanduser().resolve()
    if not browser.is_file():
        raise ValueError("Specify the absolute Chrome executable with --browser.")
    out = Path(args.out).expanduser().resolve()
    if out == ROOT or ROOT in out.parents:
        raise ValueError("Evidence directory must be outside the source checkout.")
    current = candidate()
    for name, command in AUTOMATED:
        if command[0] in ("python3", "bash") and not (ROOT / command[1]).is_file():
            raise ValueError(f"Required automated scenario {name} is missing: {command[1]}")
    target = ROOT / "src-tauri/target"
    if target.resolve() != target.absolute():
        raise ValueError("Use a checkout-local Cargo target, not a shared symlink.")
    if not (ROOT / "node_modules").is_dir() or not (ROOT / "site/node_modules").is_dir():
        raise ValueError("Install locked root and site dependencies (npm ci; npm --prefix site ci).")
    # Require a fresh output directory. Never overwrite prior evidence.
    out.mkdir(mode=0o700, parents=False, exist_ok=False)
    report = {"schema": SCHEMA, **current, "started": now(), "automated": [], "status": "running",
              "manual": list(MANUAL), "scope": "disposable macOS QA account; synthetic fixtures"}
    manual = {"schema": SCHEMA, **current, "artifact_sha256": "",
              "checks": [{"id": name, "status": "pending", "reviewer": "",
                          "tested_at": "", "observation": "", "artifact": "", "sha256": "",
                          "candidate_artifact_sha256": "",
                          "isolated_fixture": False} for name in MANUAL]}
    write_json(out / "manual.json", manual)
    checkpoint = lambda: write_json(out / "automated.json", report)
    checkpoint()
    env = environment(out, browser)
    try:
        for step in (s for s in AUTOMATED if s[0] != "packaged-native-smoke" and not s[0].startswith("browser-")):
            report["automated"].append(run_command(out, env, step))
            checkpoint()
        browser_steps(out, env, report, checkpoint)
        report["automated"].append(run_command(out, env, AUTOMATED[-1]))
        if candidate() != current:
            raise RuntimeError("Source changed during qualification")
        report["status"] = ("automated-passed" if all(s["status"] == "passed" for s in report["automated"])
                            else "automated-failed")
    except (Exception, KeyboardInterrupt) as exc:
        report["status"] = "automated-incomplete"
        report["error"] = str(exc)
    finally:
        report["finished"] = now()
        checkpoint()
    print(f"Automated result: {report['status']}. Manual checks remain pending: {out / 'manual.json'}")
    return 0 if report["status"] == "automated-passed" else 1


def validate(out, current):
    auto = json.loads((out / "automated.json").read_text())
    manual = json.loads((out / "manual.json").read_text())
    for record in (auto, manual):
        if record.get("schema") != SCHEMA or any(record.get(k) != v for k, v in current.items()):
            raise ValueError("Evidence does not match the candidate SHA/version")
    if auto.get("status") != "automated-passed":
        raise ValueError("Automated qualification not complete")
    expected = dict(AUTOMATED)
    steps = auto.get("automated", [])
    if len(steps) != len(expected) or {s.get("id") for s in steps} != set(expected):
        raise ValueError("Missing or repeated automated steps")
    for step in steps:
        if (step.get("status") != "passed" or step.get("exit_code") != 0
                or step.get("command") != list(expected[step["id"]])
                or sha256(safe_artifact(out, step.get("log"))) != step.get("sha256")):
            raise ValueError(f"Missing/failed/changed automated evidence: {step['id']}")
    digest = manual.get("artifact_sha256")
    if not isinstance(digest, str) or len(digest) != 64 or set(digest) - set("0123456789abcdef"):
        raise ValueError("Record the exact signed release candidate artifact SHA-256")
    checks = manual.get("checks", [])
    if len(checks) != len(MANUAL) or {s.get("id") for s in checks} != set(MANUAL):
        raise ValueError("Missing or repeated manual checks")
    for step in checks:
        if (step.get("status") != "passed" or step.get("isolated_fixture") is not True
                or step.get("candidate_artifact_sha256") != digest
                or not all(isinstance(step.get(k), str) and step[k].strip()
                           for k in ("reviewer", "tested_at", "observation"))):
            raise ValueError(f"Manual check still pending/failed: {step['id']}")
        when = dt.datetime.fromisoformat(step["tested_at"])
        if when.tzinfo is None or when > dt.datetime.now(dt.timezone.utc):
            raise ValueError(f"Invalid manual test time: {step['id']}")
        if sha256(safe_artifact(out, step.get("artifact"))) != step.get("sha256"):
            raise ValueError(f"Missing/changed manual evidence: {step['id']}")
    return {"state": "ready-for-release-review", **current, "artifact_sha256": digest,
            "automated_checks": len(steps), "manual_checks": len(checks),
            "note": "Evidence completeness verified; manual claims require human review. No publication authorized."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="action", required=True)
    task = subs.add_parser("run", help="Run automated qualification; does not certify manual checks")
    task.add_argument("--out", required=True)
    task.add_argument("--isolated-mac", action="store_true")
    task.add_argument("--browser", default="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    verify = subs.add_parser("verify", help="Require exact candidate, all automated and all manual evidence")
    verify.add_argument("--out", required=True)
    subs.add_parser("plan", help="Print required steps, without executing or claiming a pass")
    args = parser.parse_args()
    try:
        if args.action == "run":
            return run(args)
        if args.action == "verify":
            print(json.dumps(validate(Path(args.out).expanduser().resolve(), candidate()), indent=2))
        else:
            print(json.dumps({"automated": [name for name, _ in AUTOMATED], "manual": MANUAL,
                              "state": "not-run"}, indent=2))
        return 0
    except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
        print(f"Major-update gate: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
