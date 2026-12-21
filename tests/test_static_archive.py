import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.error import HTTPError

from scripts.static_archive import export


class StaticArchiveExport(unittest.TestCase):
    def test_exports_member_data_and_deduplicates_bill_details(self):
        members = [{"bioguide": "X000001"}, {"bioguide": "X000002"}]
        roles = {"leadership": [], "committees": []}
        bill = {"id": "118-hr-1"}
        responses = {
            "/archive/members.json": members,
            "/archive/coverage.json": [{"chamber": "senate", "year": 2024}],
            "/archive/records/X000001": [
                {"bill": bill, "action_date": "2024-01-05"},
                {"bill": None, "action_date": "2023-01-05"},
                {"bill": {"id": "118-hr-2"}, "action_date": None},
            ],
            "/archive/records/X000002": [{"bill": bill}],
            "/archive/statements/X000001": [{"kind": "Floor remarks", "date": "2024-01-06"}],
            "/archive/statements/X000002": [],
            "/archive/roles/X000001": roles,
            "/archive/roles/X000002": roles,
            "/archive/bills/118-hr-1": {"summary": "Bill summary"},
        }
        requests = []

        def fetch(path):
            requests.append(path)
            if path == "/archive/bills/118-hr-2":
                raise HTTPError(path, 404, "Bill metadata unavailable", {}, None)
            return json.dumps(responses[path]).encode()

        with TemporaryDirectory() as directory:
            root = Path(directory)
            self.assertEqual(export(root, fetch), ["X000001", "X000002"])
            for path, response in responses.items():
                self.assertEqual(requests.count(path), 1)
                if not path.startswith(("/archive/records/", "/archive/statements/")):
                    output = root / (path.lstrip("/") + ("" if path.endswith(".json") else ".json"))
                    self.assertEqual(json.loads(output.read_bytes()), response)
            def published(path):
                return json.loads((root / "archive" / path).read_bytes())

            self.assertEqual(published("records/X000001.json"), {
                "2024": {"Vote": 1, "Floor remarks": 1}, "2023": {"Vote": 1},
                "undated": {"Vote": 1},
            })
            for index, key in enumerate(("2024", "2023", "undated")):
                self.assertEqual(published(f"records/X000001/{key}.json"),
                                 responses["/archive/records/X000001"][index:index + 1])
            self.assertEqual(published("statements/X000001/2024.json"),
                             responses["/archive/statements/X000001"])
            self.assertFalse((root / "archive/statements/X000002").exists())
            self.assertFalse((root / "archive/bills/118-hr-2.json").exists())

    def test_unexpected_response_fails_the_export(self):
        with TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ValueError, "/archive/members.json"):
                export(Path(directory), lambda _: b"{}")
