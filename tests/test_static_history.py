import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.static_history import export


class StaticHistory(unittest.TestCase):
    def test_split_keeps_chamber_totals_and_only_served_member_periods(self):
        member = dict(id="icpsr-1", name="Example Member", party="D", shared=30,
                      opposed=5, party_opposed=2, party_shared=20)
        totals = [
            dict(congress=1, rolls=30, dimensions=2, fitted=12),
            dict(congress=2, rolls=0, dimensions=None, fitted=0),
        ]
        periods = [dict(totals[0], members=[member, dict(member, party="R")]),
                   dict(totals[1], members=[])]

        def fetch(path):
            self.assertEqual(path, "/archive/spectrum/history.json?chamber=house&types=passage%2Cother")
            return json.dumps(periods).encode()

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, "house", "passage,other", fetch)
            directory = root / "data/history/house/passage,other"
            self.assertEqual(json.loads((directory / "totals.json").read_text()), totals)
            members = directory / "members"
            self.assertEqual(set(members.iterdir()), {members / f"{i}.json" for i in range(128)})
            self.assertEqual(json.loads((members / "89.json").read_text()), {"icpsr-1": {"1": member}})
            self.assertEqual(json.loads((members / "0.json").read_text()), {})
