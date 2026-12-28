from concurrent.futures import ThreadPoolExecutor
import gzip
import json
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scripts import cloud_refresh


class CloudRefreshTest(unittest.TestCase):
    def test_opening_day_requires_resolved_current_terms(self):
        query = Path("scripts/check_roster.sql").read_text()
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        db.executescript("""
            CREATE TABLE casts(version_id, chamber, congress, bioguide);
            CREATE TABLE rolls(version_id, action_date);
            CREATE TABLE member_terms(bioguide, chamber, start_date, end_date);
            INSERT INTO rolls VALUES (1, '2026-12-22'), (2, '2027-01-03'), (3, '2027-01-04');
            INSERT INTO casts VALUES (1, 'house', 119, NULL),
                                     (2, 'house', 120, 'A000001'),
                                     (3, 'senate', 120, 'B000002');
            INSERT INTO member_terms VALUES ('A000001', 'house', '2025-01-03', '2027-01-03'),
                                            ('B000002', 'senate', '2023-01-03', '2029-01-03');
        """)
        self.assertEqual(db.execute(query).fetchone(), (1,))
        db.execute("INSERT INTO member_terms VALUES ('A000001', 'house', '2027-01-03', '2029-01-03')")
        self.assertEqual(db.execute(query).fetchone(), (0,))
        db.execute("INSERT INTO casts VALUES (3, 'senate', 120, NULL), (3, 'senate', 120, 'A000001')")
        self.assertEqual(db.execute(query).fetchone(), (2,))

    def test_round_trip_and_detect_corrupt_or_empty_checkpoint(self):
        with TemporaryDirectory() as temp, patch.object(cloud_refresh, "PART_SIZE", 4):
            source = Path(temp) / "next"
            restored = Path(temp) / "restored"
            objects = {}
            source.write_bytes(b"test-archive")
            with patch.object(cloud_refresh, "put", side_effect=objects.__setitem__):
                cloud_refresh.stage_checkpoint(source)
                self.assertEqual(list(objects)[-1], "/checkpoint/manifest.json")
                source.write_bytes(b"")
                with self.assertRaisesRegex(ValueError, "Empty"):
                    cloud_refresh.stage_checkpoint(source)
            with patch.object(cloud_refresh, "get", side_effect=lambda key: objects[key.removeprefix("/previous")]):
                cloud_refresh.download_checkpoint(restored)
                self.assertEqual(restored.read_bytes(), b"test-archive")
                objects["/checkpoint/part-001"] = b"oops"
                with self.assertRaisesRegex(ValueError, "part digest"):
                    cloud_refresh.download_checkpoint(restored)

    def test_staging_new_session_preserves_earlier_direct_routes(self):
        with TemporaryDirectory() as temp, ThreadPoolExecutor(max_workers=2) as pool:
            output = Path(temp) / "update-opening"
            previous = "/maps/house/passage/119/sign.json"
            first = "/maps/house/passage/120/sign.json"
            manifest = {previous: "update-previous", first: output.name,
                        "/rolls/modern/2027.json": output.name}
            for key, release in manifest.items():
                if release == output.name:
                    path = output / "data" / key[1:]
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(b"{}")
            (output / "manifest.json").write_text(json.dumps(manifest))
            (output / "site/archive").mkdir(parents=True)
            (output / "site/archive/index.html").write_text("<html></html>")
            (output / "site/cloudflare-data.mjs").write_text("export {}")
            objects = {}
            with patch.object(cloud_refresh, "put", side_effect=objects.__setitem__):
                self.assertEqual(cloud_refresh.stage_release(output, pool), 2)
            self.assertEqual(json.loads(objects["/artifact/direct.json"]),
                             {previous: "update-previous", first: output.name})
            self.assertEqual(gzip.decompress(objects["/release" + first]), b"{}")
            self.assertNotIn("/release" + previous, objects)
