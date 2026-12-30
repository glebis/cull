import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from PIL import Image
import capture_one as c


def variant(uid, rating):
    return f'<VAR><E K="UUID" V="{uid}"/><AL><E K="Basic_Rating" V="{rating}"/><E K="Exposure" V="1"/></AL></VAR>'


class TestSession(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.root = self.base / "shoot"
        self.folder = self.root / "Capture"
        self.settings = self.folder / "CaptureOne/Settings1670"
        self.settings.mkdir(parents=True)
        self.db = self.root / "shoot.cosessiondb"
        self.db.write_bytes(b"opaque")
        self.src = self.folder / "same.JPG"
        Image.new("RGB", (24, 18), "blue").save(self.src)
        self.cos = self.settings / "same.JPG.cos"
        self.cos.write_text("<IMG>" + variant("a", 2) + variant("b", 4) + "</IMG>")
        self.out = self.root / "Output"
        self.out.mkdir()
        self.dest = self.base / "test.db"

    def test_cli(self):
        links = []
        for uid, color in [("a", "green"), ("b", "red")]:
            path = self.out / (uid + ".tif")
            Image.new("RGB", (18, 12), color).save(path)
            links.append(
                dict(
                    original="Capture/same.JPG",
                    output="Output/" + path.name,
                    original_sha256=c.sha(self.src),
                    output_sha256=c.sha(path),
                    variant_uuid=uid,
                )
            )
        manifest = self.base / "links.json"
        manifest.write_text(json.dumps(links))

        def run():
            return subprocess.run(
                [
                    sys.executable,
                    c.__file__,
                    self.db,
                    "--manifest",
                    manifest,
                    "--new-db",
                    self.dest,
                ],
                capture_output=True,
            )

        result = run()
        self.assertEqual(result.returncode, 0, result.stderr)
        with sqlite3.connect(self.dest) as db:
            self.assertEqual(
                db.execute(
                    "select count(*) from projects join collection_items on projects.id=collection_id where collection_type='session'"
                ).fetchone(),
                (3,),
            )
            self.assertEqual(
                db.execute(
                    "select star_rating from selections order by star_rating"
                ).fetchall(),
                [(2,), (4,)],
            )
            self.assertEqual(
                db.execute("select count(*) from media_files").fetchone(), (3,)
            )
            metadata = [
                json.loads(v) for (v,) in db.execute("select value from image_metadata")
            ]
            self.assertEqual(
                [v["variant_uuid"] for v in metadata if v["role"] == "render"],
                ["a", "b"],
            )
        old = c.sha(self.dest)
        self.assertNotEqual(run().returncode, 0)
        self.assertEqual(c.sha(self.dest), old)
        for key in ["variant_uuid", "original_sha256", "output_sha256", "output"]:
            with self.assertRaises(ValueError):
                c.associate(c.scan(self.db), [dict(links[0], **{key: "../unknown"})])
        with self.assertRaises(ValueError):
            c.associate(c.scan(self.db), links * 2)

    def test_stem(self):
        (self.folder / "same.RAF").touch()
        (self.folder / "same.xmp").write_text("unchanged")
        (self.settings / "same.RAF.cos").write_text(
            "<IMG>" + variant("r", 5) + "</IMG>"
        )
        self.cos.write_text("<IMG>" + variant("j", 1) + "</IMG>")
        p = c.scan(self.folder)
        self.assertEqual([x["stars"] for x in p["assets"].values()], [1, 5])
        self.assertTrue(any("shared stem" in w for w in p["warnings"]))
        self.assertEqual((self.folder / "same.xmp").read_text(), "unchanged")

    def test_snapshot_and_exclusions(self):
        trash = self.root / "Trash"
        trash.mkdir()
        (trash / "deleted.RAF").touch()
        (self.out / "same.JPG").touch()
        (self.settings / "same.JPG.comask").touch()
        plan = c.scan(self.db)
        self.assertEqual(plan["excluded_trash"], ["Trash/deleted.RAF"])
        self.assertEqual(plan["unverified_outputs"], ["Output/same.JPG"])
        self.assertEqual(
            len(plan["assets"]["Capture/same.JPG"]["native_settings_only"]), 2
        )
        self.cos.write_text("<IMG>" + variant("a", 3) + "</IMG>")
        with self.assertRaisesRegex(ValueError, "settings changed"):
            c.publish(plan, self.dest)
        self.assertFalse(self.dest.exists())
        plan = c.scan(self.db)
        self.src.unlink()
        with self.assertRaises(FileNotFoundError):
            c.publish(plan, self.dest)
        self.assertFalse(self.dest.exists())

    def test_missing(self):
        self.src.unlink()
        self.assertIn("missing original", c.scan(self.db)["warnings"][0])
        with self.assertRaises(FileNotFoundError):
            c.scan(self.src)
        with self.assertRaises(ValueError):
            c.publish(c.scan(self.db), self.dest)

    def test_invalid(self):
        for xml in [
            "<IMG>" + variant("x", 9) + "</IMG>",
            "<!DOCTYPE A><IMG/>",
            "<broken>",
        ]:
            self.cos.write_text(xml)
            p = c.scan(self.db)
            self.assertTrue(p["warnings"])
            self.assertIsNone(p["assets"]["Capture/same.JPG"]["stars"])
        for name in ["x.eip", "x.cocatalog"]:
            (self.folder / name).touch()
            with self.assertRaises(ValueError):
                c.scan(self.folder / name)

    def test_duplicate(self):
        os.link(self.src, self.folder / "z.JPG")
        (self.folder / "linked.JPG").symlink_to(self.src)
        plan = c.scan(self.db)
        self.assertEqual(len(plan["assets"]), 1)
        self.assertTrue(any("duplicate path" in w for w in plan["warnings"]))
        with self.assertRaises(ValueError):
            c.publish(plan, self.root / "no.db")
        (self.folder / "copy.JPG").write_bytes(self.src.read_bytes())
        with self.assertRaises(ValueError):
            c.publish(c.scan(self.db), self.dest)
        self.assertFalse(self.dest.exists())


if __name__ == "__main__":
    unittest.main()
