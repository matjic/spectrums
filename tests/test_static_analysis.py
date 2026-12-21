import json
import tempfile
import unittest
from pathlib import Path

from scripts.static_analysis import export


class StaticAnalysisTest(unittest.TestCase):
    def test_exports_one_file_per_member_including_empty_analysis(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive = root / "archive"
            archive.mkdir()
            (archive / "members.json").write_text(
                json.dumps([{"bioguide": "A000001"}, {"bioguide": "B000002"}])
            )
            populated = {"years": [{"source_id": "A000001", "yes_rolls": ["1"], "no_rolls": []}]}
            empty = {"years": []}
            payloads = {
                "/archive/analysis-export/A000001": populated,
                "/archive/analysis-export/B000002": empty,
            }

            def fetch(path):
                return json.dumps(payloads.pop(path)).encode()

            export(root, fetch)

            self.assertFalse(payloads)
            for member_id, expected in (("A000001", populated), ("B000002", empty)):
                output = archive / "analysis" / f"{member_id}.json"
                self.assertEqual(json.loads(output.read_text()), expected)
