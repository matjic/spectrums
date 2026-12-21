import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.error import HTTPError

from scripts.static_panels import export


class PanelExport(unittest.TestCase):
    def test_copies_modern_panels_and_represents_missing_neighbors(self):
        catalog = dict(subjects=["Agriculture"], measures=[[107, "Agriculture", [0]]])
        groups = dict(committees=[], leadership=[], caucuses=[])
        neighbors = dict(rolls=0, neighbors=[])
        responses = {
            "/archive/spectrum/topics.json?chamber=senate": catalog,
            "/archive/groups/107?chamber=senate": groups,
            "/archive/spectrum/107/neighbors/A000001?chamber=senate": neighbors,
        }
        requested = []

        def fetch(path):
            requested.append(path)
            if path == "/archive/spectrum/107/neighbors/A000002?chamber=senate":
                raise HTTPError(path, 404, "missing", {}, None)
            return json.dumps(responses[path]).encode()

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            passage = root / "maps/senate/passage/107"
            passage.mkdir(parents=True)
            (passage / "sign.json").write_text(
                json.dumps(dict(members=[dict(id="A000001"), dict(id="A000002")]))
            )
            export(root, "senate", 106, 107, fetch)
            output = root / "panels/senate"
            for path, expected in {
                "topics.json": catalog,
                "groups/107.json": groups,
                "neighbors/107/A000001.json": neighbors,
                "neighbors/107/A000002.json": None,
            }.items():
                self.assertEqual(json.loads((output / path).read_bytes()), expected)
            self.assertEqual(len(requested), 4)

    def test_skips_historical_only_range(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, "house", 1, 106, lambda path: self.fail(path))
            self.assertEqual(list(root.iterdir()), [])
