import json
import unittest

from scripts.static_topic_data import pack_votes


class TopicData(unittest.TestCase):
    def test_packing_keeps_changes_of_party_and_missing_records(self):
        bills = [dict(version_id=n, year=2024, number=n) for n in (3, 1, 4, 2)]
        person = dict(id="A", metadata=[["A", "CA", "D"], ["A", "CA", "I"]],
                      casts=[[1, 0, "Aye"], [3, 1, "Present"], [4, 1, "Nay"]])
        data = json.loads(pack_votes(dict(bills=bills, people=[person])))
        self.assertEqual(data["people"][0]["votes"], "B.DF")
        self.assertNotIn("casts", data["people"][0])
        self.assertEqual(data["bills"], bills)
