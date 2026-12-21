import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.static_historical import export


class StaticHistorical(unittest.TestCase):
    def test_exports_full_roster_for_historical_periods_only(self):
        records = {
            "A000001": dict(name="Example One", chamber="house", congress=106,
                            rolls=[dict(number=2, choice="Paired Yea")]),
            "icpsr-2": dict(name="Example Two", chamber="house", congress=106, rolls=[]),
        }

        def fetch(path):
            self.assertEqual(path, "/archive/historical/period.json?chamber=house&congress=106")
            return json.dumps(records).encode()

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, "house", 106, 119, fetch)
            directory = root / "archive/historical/house/106"
            self.assertEqual(
                {p.stem: json.loads(p.read_text()) for p in directory.iterdir()},
                records,
            )
