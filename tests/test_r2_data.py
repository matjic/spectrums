import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.r2_data import compact


class RollPacking(unittest.TestCase):
    def test_votes_share_a_roll_and_preserve_individual_corrections(self):
        with TemporaryDirectory() as tmp:
            dest = Path(tmp) / "rolls.json"
            paths = []
            for person, choice in [('A', 'No'), ('B', 'Aye')]:
                path = Path(tmp) / person / '2024.json'
                path.parent.mkdir()
                path.write_text(json.dumps([dict(chamber='house', congress=118, session=2,
                    number=14, title='Test', choice=choice, correction_url=person)]))
                paths.append(path)
            self.assertEqual(compact((paths, False, dest)), (2, 1))
            data = json.loads(dest.read_bytes())
            self.assertEqual(data['members']['B'][1], [{'choice':'Aye','correction_url':'B'}])
            self.assertNotIn('choice', data['rolls'][0])
            paths[1].write_text(paths[1].read_text().replace('Test', 'Different'))
            with self.assertRaises(ValueError):
                compact((paths, False, dest))

    def test_historical_keeps_names_and_roll_order(self):
        with TemporaryDirectory() as tmp:
            dest = Path(tmp) / 'table.json'
            path = Path(tmp) / 'icpsr-2.json'
            path.write_text(json.dumps(dict(name='M', rolls=[
                dict(number=10, choice='Yea'), dict(number=3, choice='Nay')])))
            self.assertEqual(compact(([path], True, dest)), (2, 2))
            self.assertEqual(json.loads(dest.read_bytes())['members']['icpsr-2'],
                             [{'name':'M'}, [{'choice':'Yea'}, {'choice':'Nay'}], [0,1], 'AB'])
