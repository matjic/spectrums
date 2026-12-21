import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from static_ideas import export


class StaticIdeasTest(unittest.TestCase):
    def test_partitions_details_and_keeps_choices_separate(self):
        bill = {
            "id": "118-hr-7888",
            "title": "Intelligence",
            "area": "Government",
            "keywords": {"intelligence": [["intellig"], 2], "the": [[], 1]},
            "related": [{"id": "118-s-1", "score": 0.8}],
            "votes": [{"choice": None, "choices": {"X000001": "Nay"}}],
        }
        urls = {
            "/_static/ideas/members": {"X000001": "A Member"},
            "/_static/ideas/bills?after=": [bill],
            "/_static/ideas/bills?after=118-hr-7888": [],
        }
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            export(root, lambda path: json.dumps(urls[path]).encode())
            data = root / "archive/ideas/data"

            def read(path):
                return json.loads((data / path).read_bytes())

            row = 118_000_000
            self.assertEqual(read("catalog/118-0.json")[0]["id"], bill["id"])
            self.assertEqual(read("numbers/11.json")["118hr7888"], [row])
            self.assertEqual(read("numbers/hr.json")["hr7888"], [row])
            self.assertEqual(read("words/in.json")["intelligence"], ["intellig"])
            self.assertEqual(read("words/th.json")["the"], [])
            self.assertEqual(read("postings/in.json")["intellig"], [[row, 2]])
            detail = read("bills/118-hr-7888.json")
            self.assertEqual(detail["related"], bill["related"])
            self.assertEqual(detail["votes"], [{"choice": None}])
            self.assertTrue(detail["has_choices"])
            self.assertEqual(read("choices/118-hr-7888.json"), [{"X000001": "Nay"}])
