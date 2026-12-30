"""Inspect a Capture One folder or create an isolated, referenced Cull session."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import subprocess
import sys
import tempfile
from collections import defaultdict
from datetime import datetime, timezone
from uuid import uuid4
import xml.etree.ElementTree as ET

SCHEMA = Path(__file__).resolve().parents[1] / "src-tauri/src/db_core/schema.sql"
RASTER = {".jpg", ".jpeg", ".tif", ".tiff", ".png"}
MEDIA = RASTER | {".raf"}
PACKAGES = {
    ".cocatalog",
    ".cocatalogdb",
    ".eip",
    ".photoslibrary",
    ".app",
    ".bundle",
    ".photolibrary",
}


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def variants(path):
    if path.stat().st_size > 8_000_000:
        raise ValueError("oversized settings")
    xml = path.read_bytes().decode("utf-8-sig")
    if "<!" in xml or "\x00" in xml:
        raise ValueError("unsupported XML")
    doc = ET.fromstring(xml)
    if doc.tag != "IMG" or not doc.findall("VAR"):
        raise ValueError("unrecognized settings")
    result = []
    for v in doc.findall("VAR"):
        ids = v.findall("./E[@K='UUID']")
        ratings = v.findall("./AL/E[@K='Basic_Rating']")
        value = ratings[0].get("V", "") if len(ratings) == 1 else ""
        result.append(
            dict(
                uuid=ids[0].get("V") if len(ids) == 1 else None,
                stars=int(value) if re.fullmatch("[0-5]", value) else None,
                invalid_rating=bool(ratings and not re.fullmatch("[0-5]", value)),
                untranslated=sorted(
                    {
                        e.get("K", "?")
                        for e in v.findall("./AL/E")
                        if e.get("K") != "Basic_Rating"
                    }
                ),
            )
        )
    return result


def scan(source):
    if source.is_symlink():
        raise ValueError("select a local session, not a link")
    source = source.resolve(strict=True)
    if any(
        p.suffix.lower() in PACKAGES or p.name.casefold() == "captureone"
        for p in (source, *source.parents)
    ):
        raise ValueError("catalog, EIP or internal settings not supported")
    if source.is_file() and source.suffix.lower() != ".cosessiondb":
        raise ValueError("choose .cosessiondb or a folder")
    root = source if source.is_dir() else source.parent
    if root.name.casefold() in {"output", "trash"} and any(
        root.parent.glob("*.cosessiondb")
    ):
        raise ValueError("select the owning session to distinguish renders and trash")
    session = (
        source.is_file()
        or any(root.glob("*.cosessiondb"))
        or (root / "Capture").is_dir()
    )
    objects, settings, stems = {}, defaultdict(list), defaultdict(list)
    outputs, trash, warnings, databases = [], [], [], []
    seen = set()

    def walk(folder, role):
        for p in sorted(folder.iterdir()):
            rel = p.relative_to(root).as_posix()
            ext = p.suffix.lower()
            if p.name.startswith("."):
                continue
            if (
                p.is_symlink()
                or ext in PACKAGES
                or getattr(p.stat(), "st_flags", 0) & 0x40000000
            ):
                warnings.append("unsupported, linked or offline: " + rel)
                continue
            if p.is_dir():
                if p.name == "CaptureOne":
                    if role == "source":
                        walk(p, "settings-root")
                elif role == "settings-root":
                    if re.fullmatch(r"Settings\d*", p.name):
                        walk(p, "settings")
                elif role == "settings":
                    warnings.append("untranslated settings directory: " + rel)
                elif folder == root and p.name.lower() in ("output", "trash"):
                    walk(p, p.name.lower())
                elif (
                    folder == root
                    and session
                    and p.name.lower() not in ("capture", "selects")
                ):
                    warnings.append("custom folder requires separate review: " + rel)
                else:
                    walk(p, role)
                continue
            if not p.is_file():
                continue
            if role == "settings":
                target = (p.parents[2] / p.stem).relative_to(root).as_posix()
                settings[target].append(rel)
            elif ext == ".cosessiondb":
                databases.append(rel)
            elif ext == ".xmp":
                warnings.append("XMP left untouched: " + rel)
            elif ext in MEDIA:
                if role == "trash":
                    trash.append(rel)
                elif role == "output":
                    outputs.append(rel)
                elif role == "source":
                    stat = p.stat()
                    key = (stat.st_dev, stat.st_ino)
                    if key in seen:
                        warnings.append("duplicate path: " + rel)
                        continue
                    seen.add(key)
                    stems[str(p.with_suffix("")).casefold()].append(rel)
                    objects[rel] = dict(role="original", variants=[], stars=None)
            elif role == "source":
                warnings.append("unsupported file: " + rel)

    walk(root, "source")
    for paths in stems.values():
        if len(paths) > 1:
            warnings.append("shared stem, no shared metadata: " + ", ".join(paths))
    for target, paths in settings.items():
        if target not in objects:
            warnings.append(
                "missing original or unmatched settings: " + ", ".join(paths)
            )
            continue
        obj = objects[target]
        obj["native_settings_only"] = paths
        cos = [p for p in paths if p.lower().endswith(".cos")]
        if len(cos) != 1:
            warnings.append("missing or ambiguous .cos: " + target)
            continue
        try:
            vs = variants(root / cos[0])
        except (ET.ParseError, ValueError) as e:
            warnings.append(f"{target}: {e}")
            continue
        obj["variants"] = vs
        obj["settings_sha256"] = sha(root / cos[0])
        if any(v["invalid_rating"] for v in vs):
            warnings.append("invalid rating: " + target)
        if len({v["stars"] for v in vs}) == 1:
            obj["stars"] = vs[0]["stars"]
        else:
            warnings.append("conflicting variant ratings: " + target)
    return dict(
        root=str(root),
        databases=databases,
        assets=objects,
        excluded_trash=trash,
        unverified_outputs=outputs,
        warnings=warnings,
    )


def associate(plan, links):
    # Explicit, trusted export log only. Neither filename nor capture time proves a variant.
    root = Path(plan["root"])
    for link in links:
        src, out, uid = (link[k] for k in ("original", "output", "variant_uuid"))
        item = plan["assets"].get(src)
        if (
            not item
            or item["role"] != "original"
            or out not in plan["unverified_outputs"]
        ):
            raise ValueError("missing source or unknown/duplicate output")
        vs = [v for v in item["variants"] if uid and v["uuid"] == uid]
        if len(vs) != 1 or Path(out).suffix.lower() not in RASTER:
            raise ValueError("unverified variant")
        if (
            sha(root / src) != link["original_sha256"]
            or sha(root / out) != link["output_sha256"]
        ):
            raise ValueError("export manifest hash mismatch")
        plan["assets"][out] = dict(
            role="render",
            original=src,
            variant_uuid=uid,
            stars=vs[0]["stars"],
            sha256=link["output_sha256"],
        )
        item["sha256"] = link["original_sha256"]
        plan["unverified_outputs"].remove(out)


def dimensions(path):
    raw = path.suffix.lower() == ".raf"
    tag = "RawImageCroppedSize" if raw else "ImageSize"
    data = subprocess.check_output(
        ["exiftool", "-j", "-FileType", "-" + tag, str(path)]
    )
    meta = json.loads(data)[0]
    if meta.get("FileType") not in ({"RAF"} if raw else {"JPEG", "PNG", "TIFF"}):
        raise ValueError("unexpected media type: " + path.name)
    w, h = map(int, meta.get(tag, "").split("x"))
    if min(w, h) < 1:
        raise ValueError("invalid dimensions")
    return w, h


def insert(db, plan):
    db.execute("PRAGMA foreign_keys=ON")
    db.executescript(SCHEMA.read_text())
    now = datetime.now(timezone.utc).isoformat()
    root = Path(plan["root"])
    project = str(uuid4())
    hashes = set()
    with db:
        db.execute(
            """INSERT INTO projects(id,name,collection_type,folder_path,created_at)
                      VALUES(?,?,'session',?,?)""",
            (project, root.name, str(root), now),
        )
        for pos, (rel, item) in enumerate(plan["assets"].items()):
            path = root / rel
            if path.resolve(strict=True) != path or not path.is_relative_to(root):
                raise ValueError("changed path")
            st = path.stat()
            digest = sha(path)
            if digest != item.get("sha256", digest) or digest in hashes:
                raise ValueError("duplicate content or changed file: " + rel)
            hashes.add(digest)
            w, h = dimensions(path)
            after = path.stat()
            if (st.st_mtime_ns, st.st_size, st.st_ino) != (
                after.st_mtime_ns,
                after.st_size,
                after.st_ino,
            ):
                raise ValueError("media changed during import")
            if "settings_sha256" in item:
                cos = next(
                    root / name
                    for name in item["native_settings_only"]
                    if name.lower().endswith(".cos")
                )
                if (
                    cos.resolve(strict=True) != cos
                    or sha(cos) != item["settings_sha256"]
                ):
                    raise ValueError("settings changed during import")
            iid, fid = str(uuid4()), str(uuid4())
            fmt = path.suffix.lower()[1:]
            db.execute(
                """INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at)
                        VALUES(?,?,?,?,?,?,?,?)""",
                (iid, digest, w, h, fmt, st.st_size, now, now),
            )
            db.execute(
                """INSERT INTO media_assets(id,media_type,primary_image_id,sha256_hash,format,file_size,created_at,imported_at)
                        VALUES(?,'image',?,?,?,?,?,?)""",
                ("ma_" + iid, iid, digest, fmt, st.st_size, now, now),
            )
            db.execute(
                "INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES(?,?,?,?)",
                (fid, iid, str(path), now),
            )
            db.execute(
                "INSERT INTO media_files(id,media_asset_id,path,last_seen_at) VALUES(?,?,?,?)",
                ("mf_" + fid, "ma_" + iid, str(path), now),
            )
            db.execute(
                "INSERT INTO collection_items VALUES(?,?,?)", (project, iid, pos)
            )
            db.execute(
                "INSERT INTO image_metadata(image_id,key,value,source) VALUES(?,?,?,?)",
                (iid, "capture_one", json.dumps(dict(item, path=rel)), "capture_one"),
            )
            if item["stars"] is not None:
                db.execute(
                    "INSERT INTO selections(image_id,star_rating) VALUES(?,?)",
                    (iid, item["stars"]),
                )
        if db.execute("PRAGMA foreign_key_check").fetchall() or db.execute(
            "PRAGMA integrity_check"
        ).fetchone() != ("ok",):
            raise ValueError("invalid session database")


def publish(plan, dest):
    root = Path(plan["root"])
    dest = dest.parent.resolve(strict=True) / dest.name
    if any(
        p.name.casefold() == "captureone"
        or p.suffix.lower() in PACKAGES
        or any(p.glob("*.cosessiondb"))
        for p in dest.parents
    ):
        raise ValueError("destination inside a session or package")
    if not plan["assets"] or dest.is_relative_to(root) or dest.suffix != ".db":
        raise ValueError("need media and a new .db outside the source")
    if dest.exists() or dest.is_symlink():
        raise FileExistsError(dest)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp) / "cull.db"
        db = sqlite3.connect(stage)
        try:
            insert(db, plan)
        finally:
            db.close()
        stage.chmod(0o600)
        os.link(stage, dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--new-db", type=Path)
    args = parser.parse_args()
    plan = scan(args.source)
    if args.manifest:
        associate(plan, json.loads(args.manifest.read_text()))
    if args.new_db:
        publish(plan, args.new_db)
    print(json.dumps(plan, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        sqlite3.Error,
        subprocess.SubprocessError,
    ) as e:
        sys.exit(f"Capture One import stopped: {e}")
