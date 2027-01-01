#!/usr/bin/env python3
import importlib.util
import pathlib
import sqlite3
import struct
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("repair", pathlib.Path(__file__).with_name("repair-orientation-cache.py"))
repair = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repair)


def segment(marker, data):
    return bytes((0xff, marker)) + struct.pack(">H", len(data) + 2) + data


def exif(tag, endian="<"):
    return b"Exif\0\0" + (b"II" if endian == "<" else b"MM") + struct.pack(endian + "HIHHHIH2xI", 42, 8, 1, 274, 3, 1, tag, 0)


def jpeg(tag, endian="<", extra=b""):
    return (b"\xff\xd8" + segment(0xe1, exif(tag, endian)) + extra
            + segment(0xc0, b"\x08" + struct.pack(">HH", 960, 1440)) + b"\xff\xda")


def raf(data):
    header = bytearray(256)
    header[:16] = b"FUJIFILMCCD-RAW "
    struct.pack_into(">II", header, 84, 256, len(data))
    return bytes(header) + data


class HeaderTests(unittest.TestCase):
    def test_all_tags_and_endianness(self):
        for endian in ("<", ">"):
            for tag in range(1, 9):
                self.assertEqual(repair.jpeg_header(jpeg(tag, endian)), (tag, 1440, 960))

    def test_conflicting_invalid_and_truncated(self):
        for data in (jpeg(6, extra=segment(0xe1, exif(8))), jpeg(9), jpeg(6)[:-3], b"bad"):
            with self.assertRaises(ValueError):
                repair.jpeg_header(data)

    def test_bounded_raf_and_symlink(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            path = root / "image.raf"
            path.write_bytes(raf(jpeg(8)))
            data, sig = repair.bounded_header(path)
            self.assertEqual(repair.jpeg_header(data), (8, 1440, 960))
            self.assertEqual(sig[2], path.stat().st_size)
            link = root / "alias.raf"
            link.symlink_to(path)
            with self.assertRaises(OSError):
                repair.bounded_header(link)
            path.write_bytes(path.read_bytes()[:100])
            with self.assertRaises(ValueError):
                repair.bounded_header(path)

    def test_plan_and_remount(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for i, tag in enumerate((1, 6, 8, 4)):
                path = root / f"{i}.jpg"
                path.write_bytes(jpeg(tag))
            offline = root / "3.jpg"
            hold = root / "held"
            offline.rename(hold)
            conn = sqlite3.connect(root / "cull.db")
            conn.executescript("""CREATE TABLE images(id TEXT,sha256_hash TEXT,width INT,height INT,file_size INT);
               CREATE TABLE image_files(image_id TEXT,path TEXT,missing_at TEXT,library_member INT);""")
            for i in range(4):
                path = root / f"{i}.jpg"
                conn.execute("INSERT INTO images VALUES (?,?,?,?,?)", (str(i), "hash", 1440, 960, len(jpeg((1, 6, 8, 4)[i]))))
                conn.execute("INSERT INTO image_files VALUES (?,?,?,1)", (str(i), str(path), "old missing flag" if i == 3 else None))
            conn.execute("INSERT INTO images VALUES ('no-file','hash',1440,960,123)")
            conn.execute("INSERT INTO images VALUES ('non-library','hash',1440,960,123)")
            conn.execute("INSERT INTO image_files VALUES ('non-library',?,NULL,0)", (str(root / '3.jpg'),))
            conn.commit(); conn.close()
            p = repair.plan(root)
            self.assertEqual(p['catalog_images'], 6)
            self.assertEqual(p['library_member_images'], 4)
            self.assertEqual(p['out_of_scope'], {'no_file': 1, 'non_library_only': 1})
            self.assertEqual(p['counts'], {'upright': 1, 'candidate': 2, 'offline_or_missing': 1, 'no_file': 1, 'non_library_only': 1})
            self.assertEqual(sum(p['counts'].values()), p['catalog_images'])
            self.assertEqual([(i['width'], i['height']) for i in p['candidates']], [(960,1440)]*2)
            hold.rename(offline)
            p = repair.plan(root)
            self.assertEqual(p['counts'], {'upright': 1, 'candidate': 3, 'no_file': 1, 'non_library_only': 1})
            self.assertEqual(sum(p['counts'].values()), p['catalog_images'])
            self.assertEqual(p['candidates'][-1]['tag'], 4)
            self.assertEqual((p['candidates'][-1]['width'], p['candidates'][-1]['height']), (1440, 960))

if __name__ == "__main__":
    unittest.main()
