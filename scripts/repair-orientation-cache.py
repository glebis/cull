#!/usr/bin/env python3
"""Prepare a reviewed orientation repair of a *copy* of a Cull catalog.

Plan is read-only and probes bounded JPEG headers. Apply imports only online
non-normal-orientation sources into an isolated temporary catalog using the
new packaged Cull binary, SHA-verifies them against the old catalog, and
produces a separate catalog+thumbnail tree. It never writes the input tree or
any source photograph, never purges offline caches, and never modifies Develop
recipes. Keep the input tree as the recovery copy. This is not a full app
profile migration; preserve the rest of the profile separately.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import stat
import struct
import subprocess
import tempfile
from collections import Counter

MAX_HEADER = 1024 * 1024
MAX_RAF_PREVIEW = 128 * 1024 * 1024
DATALESS = 0x40000000
SIZES = (64, 128, 256, 800)
SOF = {0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF}


def digest(path):
    with open(path, "rb") as source:
        h = hashlib.sha256()
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def identity(path):
    m = path.lstat()
    if not stat.S_ISREG(m.st_mode) or getattr(m, "st_flags", 0) & DATALESS:
        raise OSError("not a locally materialized regular file")
    return (m.st_dev, m.st_ino, m.st_size, m.st_mtime_ns)


def bounded_header(path):
    before = identity(path)
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    with os.fdopen(os.open(path, flags), "rb") as source:
        m = os.fstat(source.fileno())
        if (m.st_dev, m.st_ino, m.st_size, m.st_mtime_ns) != before or getattr(m, "st_flags", 0) & DATALESS:
            raise OSError("source changed or became offline")
        if path.suffix.lower() == ".raf":
            header = source.read(100)
            if len(header) < 100 or header[:16] != b"FUJIFILMCCD-RAW ":
                raise ValueError("unsupported RAF header")
            offset, length = struct.unpack_from(">II", header, 84)
            if offset < 100 or not 0 < length <= MAX_RAF_PREVIEW or offset + length > before[2]:
                raise ValueError("invalid RAF preview range")
            source.seek(offset)
            data = source.read(min(length, MAX_HEADER))
        else:
            data = source.read(MAX_HEADER)
    if identity(path) != before:
        raise OSError("source changed during probe")
    return data, before


def exif_orientation(payload):
    if not payload.startswith(b"Exif\0\0"):
        return None
    tiff = payload[6:]
    if len(tiff) < 8 or tiff[:2] not in (b"II", b"MM"):
        raise ValueError("invalid EXIF TIFF header")
    endian = "<" if tiff[:2] == b"II" else ">"
    magic, offset = struct.unpack_from(endian + "HI", tiff, 2)
    if magic != 42 or offset < 8 or offset + 2 > len(tiff):
        raise ValueError("invalid EXIF IFD")
    count = struct.unpack_from(endian + "H", tiff, offset)[0]
    if offset + 2 + count * 12 > len(tiff):
        raise ValueError("truncated EXIF IFD")
    for i in range(count):
        p = offset + 2 + 12 * i
        tag, kind, n = struct.unpack_from(endian + "HHI", tiff, p)
        if tag == 274:
            if kind != 3 or n != 1:
                raise ValueError("invalid orientation field")
            value = struct.unpack_from(endian + "H", tiff, p + 8)[0]
            if not 1 <= value <= 8:
                raise ValueError("invalid orientation value")
            return value
    return None


def jpeg_header(data):
    if not data.startswith(b"\xff\xd8"):
        raise ValueError("not a JPEG")
    pos, orientation, dims = 2, None, None
    while pos < len(data):
        if data[pos] != 0xff:
            raise ValueError("invalid JPEG segment")
        while pos < len(data) and data[pos] == 0xff:
            pos += 1
        if pos == len(data):
            break
        marker = data[pos]
        pos += 1
        if marker in (0xDA, 0xD9):
            if dims:
                return orientation or 1, *dims
            break
        if marker == 0x01 or 0xD0 <= marker <= 0xD7:
            continue
        if pos + 2 > len(data):
            break
        length = struct.unpack_from(">H", data, pos)[0]
        if length < 2 or pos + length > len(data):
            raise ValueError("JPEG header exceeds probe budget or is truncated")
        payload = data[pos + 2:pos + length]
        if marker == 0xE1:
            value = exif_orientation(payload)
            if value is not None:
                if orientation is not None and value != orientation:
                    raise ValueError("conflicting orientation tags")
                orientation = value
        if marker in SOF:
            if len(payload) < 5:
                raise ValueError("truncated JPEG dimensions")
            h, w = struct.unpack_from(">HH", payload, 1)
            if not w or not h:
                raise ValueError("invalid JPEG dimensions")
            dims = w, h
        pos += length
    raise ValueError("JPEG header incomplete")


def ro(path):
    # Closed, checkpointed WAL databases may lack shm/wal files. On macOS
    # older SQLite cannot read those in mode=ro without immutable. Never use
    # immutable if there is a live WAL: the caller supplies an offline copy.
    wal = Path(str(path) + "-wal")
    mode = "?mode=ro" if wal.exists() and wal.stat().st_size else "?mode=ro&immutable=1"
    return sqlite3.connect(path.resolve().as_uri() + mode, uri=True)


def cache_path(root, image_id, size):
    if not image_id or Path(image_id).name != image_id or image_id in (".", ".."):
        raise ValueError("unsafe image ID")
    return root / "thumbnails" / (f"{image_id}.jpg" if size == 800 else f"{image_id}_{size}.jpg")


def plan(root):
    rows = {}
    with ro(root / "cull.db") as conn:
        catalog_images = conn.execute("SELECT count(*) FROM images").fetchone()[0]
        no_file = conn.execute("""SELECT count(*) FROM images i WHERE NOT EXISTS
            (SELECT 1 FROM image_files f WHERE f.image_id=i.id)""").fetchone()[0]
        non_library_only = conn.execute("""SELECT count(*) FROM images i WHERE EXISTS
            (SELECT 1 FROM image_files f WHERE f.image_id=i.id) AND NOT EXISTS
            (SELECT 1 FROM image_files f WHERE f.image_id=i.id AND f.library_member=1)""").fetchone()[0]
        for row in conn.execute("""SELECT i.id, i.sha256_hash, i.width, i.height, i.file_size,
                  f.path, f.missing_at FROM images i JOIN image_files f ON i.id=f.image_id
                  WHERE f.library_member=1 ORDER BY i.id,f.path"""):
            rows.setdefault(row[0], []).append(row)
    out_of_scope = {"no_file": no_file, "non_library_only": non_library_only}
    if len(rows) + sum(out_of_scope.values()) != catalog_images:
        raise ValueError("catalog scope counts do not account for every image")
    counts = Counter(out_of_scope)
    candidates = []
    deferred = []
    for ident, copies in rows.items():
        status = "unsupported"
        for _, sha, width, height, size, source, missing in copies:
            path = Path(source)
            if path.suffix.lower() not in (".jpg", ".jpeg", ".raf"):
                continue
            if not path.is_absolute():
                status = "offline_or_missing"
                continue
            try:
                data, signature = bounded_header(path)
                if signature[2] != size:
                    status = "source_size_changed"
                    continue
                tag, w, h = jpeg_header(data)
            except OSError:
                status = "offline_or_missing"
                continue
            except (ValueError, struct.error):
                status = "unreadable_header"
                continue
            if tag == 1:
                status = "upright"
                break
            if tag >= 5:
                w, h = h, w
            # Always stage non-normal orientation rather than trusting old
            # metadata alone: EXIF 2–4 and square images can need repair too.
            candidates.append({"id": ident, "sha256": sha, "path": source,
                               "signature": list(signature), "tag": tag,
                               "width": w, "height": h,
                               "old_width": width, "old_height": height})
            status = "candidate"
            break
        counts[status] += 1
        if status not in ("unsupported", "upright", "candidate"):
            deferred.append({"id": ident, "status": status})
    return {"schema": 2, "catalog": str(root.resolve()), "catalog_images": catalog_images,
            "library_member_images": len(rows), "out_of_scope": out_of_scope,
            "counts": dict(counts), "candidates": candidates, "deferred": deferred}


def write_json(path, data):
    with path.open("x", encoding="utf-8") as out:
        json.dump(data, out, indent=2, sort_keys=True)
        out.write("\n")


def copy_catalog(source, output):
    # The output must be new. A partial failure never overwrites the input.
    if not (source / "thumbnails").is_dir() or (source / "thumbnails").is_symlink():
        raise ValueError("expected ordinary thumbnail directory")
    cache_bytes = 0
    for item in (source / "thumbnails").rglob("*"):
        if item.is_symlink() or not (item.is_file() or item.is_dir()):
            raise ValueError("refusing unusual cache entry")
        if item.is_file():
            cache_bytes += item.stat().st_size
    # Space for the copy, the worst-case stage, and a 1 GiB reserve.
    required = 2 * cache_bytes + (source / "cull.db").stat().st_size + 1024**3
    if shutil.disk_usage(output.parent).free < required:
        raise OSError("insufficient space for output, stage and 1 GiB reserve")
    output.mkdir(mode=0o700)
    with ro(source / "cull.db") as src, sqlite3.connect(output / "cull.db") as dst:
        src.backup(dst)
    shutil.copytree(source / "thumbnails", output / "thumbnails", copy_function=shutil.copy2)


def apply(source, output, candidate, document, expected_candidate_sha):
    if document.get("schema") != 2 or document.get("catalog") != str(source.resolve()):
        raise ValueError("plan does not refer to source catalog")
    # Re-probe to detect a changed plan, but do not require previously offline
    # photos to stay offline. Newly available photos require a fresh plan.
    fresh = plan(source)
    for key in ("catalog_images", "library_member_images", "out_of_scope"):
        if document[key] != fresh[key]:
            raise ValueError("catalog scope changed; create a fresh plan")
    if sum(document["counts"].values()) != document["catalog_images"]:
        raise ValueError("plan counts do not account for every catalog image")
    current = {i["id"]: i for i in fresh["candidates"]}
    requested = document["candidates"]
    if len({x["id"] for x in requested}) != len(requested) or len(requested) != document["counts"].get("candidate", 0):
        raise ValueError("planned candidate count or IDs are inconsistent")
    candidate_sha = digest(candidate)
    if candidate_sha != expected_candidate_sha.lower():
        raise ValueError("candidate binary SHA-256 does not match verified build")
    copy_catalog(source, output)
    receipt = {"schema": 2, "source": str(source.resolve()), "candidate_sha256": candidate_sha,
               "catalog_images": document["catalog_images"], "library_member_images": document["library_member_images"],
               "out_of_scope": document["out_of_scope"], "plan_counts": document["counts"],
               "results": [], "deferred": document["deferred"], "complete": False}
    with tempfile.TemporaryDirectory(prefix="orientation-stage-", dir=output.parent) as temp:
        stage = Path(temp)
        home = stage / "home"
        home.mkdir()
        usable = []
        for item in requested:
            if current.get(item["id"]) != item:
                receipt["results"].append({"id": item["id"], "status": "changed_or_offline"})
            else:
                usable.append(item)
        env = {**os.environ, "HOME": str(home), "CFFIXED_USER_HOME": str(home)}
        for offset in range(0, len(usable), 24):
            batch = usable[offset:offset + 24]
            params = stage / f"params-{offset}.json"
            write_json(params, {"file_paths": [i["path"] for i in batch]})
            proc = subprocess.run([str(candidate), "--db", str(stage / "cull.db"), "--app-data-dir", str(stage), "--json", "call_tool", "import_files", "--params-file", str(params)],
                                  env=env, capture_output=True, text=True, timeout=600)
            if proc.returncode != 0 or not (stage / "cull.db").is_file():
                for item in batch:
                    receipt["results"].append({"id": item["id"], "status": "candidate_import_failed", "exit_code": proc.returncode})
                continue
            with ro(stage / "cull.db") as conn:
                generated = {r[0]: r[1:] for r in conn.execute("SELECT sha256_hash,id,width,height,file_size FROM images")}
            with sqlite3.connect(output / "cull.db") as out:
                for item in batch:
                    ident = item["id"]
                    result = {"id": ident}
                    try:
                        try:
                            actual_identity = list(identity(Path(item["path"])))
                        except OSError:
                            result["status"] = "changed_or_offline"
                            receipt["results"].append(result)
                            continue
                        if actual_identity != item["signature"]:
                            raise ValueError("source changed")
                        new_id, w, h, size = generated[item["sha256"]]
                        if (w, h) != (item["width"], item["height"]) or size != item["signature"][2]:
                            raise ValueError("candidate dimensions or size mismatch")
                        old = out.execute("SELECT sha256_hash,width,height FROM images WHERE id=?", (ident,)).fetchone()
                        if old != (item["sha256"], item["old_width"], item["old_height"]):
                            raise ValueError("catalog changed")
                        old_paths = [cache_path(output, ident, s) for s in SIZES]
                        new_paths = [cache_path(stage, new_id, s) for s in SIZES]
                        # Validate all four staged files before changing the clone.
                        staged_hashes = {str(s): digest(p) for s, p in zip(SIZES, new_paths)}
                        old_hashes = {str(s): digest(p) if p.is_file() else None for s, p in zip(SIZES, old_paths)}
                        if old_hashes == staged_hashes and old[1:] == (w, h):
                            result["status"] = "already_current"
                        else:
                            for src, dst in zip(new_paths, old_paths):
                                shutil.copy2(src, dst)
                            direction = "portrait" if h > w else "landscape" if w > h else "square"
                            out.execute("UPDATE images SET width=?,height=?,aspect_ratio=?,orientation=?,megapixels=? WHERE id=?",
                                        (w, h, w / h, direction, w * h / 1e6, ident))
                            result.update(status="repaired", before=old_hashes, after=staged_hashes,
                                          old_dimensions=list(old[1:]), dimensions=[w, h])
                    except (KeyError, OSError, ValueError) as error:
                        # No copy occurs before all verification. I/O error while
                        # copying makes this entire clone ineligible for rollout.
                        if isinstance(error, OSError):
                            raise
                        result.update(status="verification_failed", detail=str(error))
                    receipt["results"].append(result)
    with ro(output / "cull.db") as check:
        if check.execute("PRAGMA integrity_check").fetchone() != ("ok",):
            raise RuntimeError("repaired clone failed integrity check")
    receipt["counts"] = dict(Counter(x["status"] for x in receipt["results"]))
    if digest(candidate) != candidate_sha:
        raise RuntimeError("candidate binary changed during repair")
    receipt["all_requested_verified"] = all(x["status"] in ("repaired", "already_current") for x in receipt["results"])
    receipt["complete"] = True
    write_json(output / "orientation-repair-receipt.json", receipt)
    return receipt


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--source", required=True, type=Path, help="offline catalog copy with cull.db and thumbnails")
    sub = p.add_subparsers(dest="action", required=True)
    q = sub.add_parser("plan")
    q.add_argument("--plan", required=True, type=Path)
    q = sub.add_parser("apply")
    q.add_argument("--plan", required=True, type=Path)
    q.add_argument("--candidate", required=True, type=Path, help="verified new packaged Cull executable")
    q.add_argument("--candidate-sha256", required=True, help="SHA-256 recorded for the verified executable")
    q.add_argument("--output", required=True, type=Path, help="new, nonexistent clone directory")
    a = p.parse_args()
    source = a.source.resolve(strict=True)
    # Never point the utility at either installed application profile. The
    # caller makes an offline, recoverable catalog copy first. Refuse an
    # opened DB even if it is in another location.
    live_profiles = (Path.home() / "Library/Application Support").resolve()
    if live_profiles in source.parents:
        p.error("use a separate offline catalog copy, not an installed app profile")
    db_path = source / "cull.db"
    if not db_path.is_file() or db_path.is_symlink():
        p.error("source must contain a regular cull.db")
    lsof = shutil.which("lsof")
    if lsof:
        opened = subprocess.run([lsof, "-t", str(db_path)], capture_output=True, text=True)
        if opened.stdout.strip():
            p.error("source database is open; use a closed offline copy")
        if opened.returncode not in (0, 1):
            p.error("unable to establish whether source database is open")
    else:
        p.error("lsof is required to verify the offline source copy")
    if a.action == "plan":
        plan_path = a.plan.resolve()
        if plan_path == source or source in plan_path.parents:
            p.error("plan must be written outside the source catalog")
        document = plan(source)
        write_json(a.plan, document)
        print(json.dumps({"catalog_images": document["catalog_images"],
                          "library_member_images": document["library_member_images"],
                          "out_of_scope": document["out_of_scope"],
                          "counts": document["counts"]}, sort_keys=True))
    else:
        candidate = a.candidate.resolve(strict=True)
        output = a.output.resolve()
        if output == source or source in output.parents or output.exists():
            p.error("output must be a new directory outside the source catalog")
        receipt = apply(source, output, candidate, json.loads(a.plan.read_text()), a.candidate_sha256)
        print(json.dumps(receipt["counts"], sort_keys=True))
        if not receipt["all_requested_verified"]:
            raise SystemExit(1)


if __name__ == "__main__":
    main()
