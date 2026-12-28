import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import parse_qs, urlsplit

from scripts.export_maps import export


def fixture(path):
    if path == "/archive/spectrum":
        return (Path(__file__).parents[1] / "src/spectrum.html").read_bytes()
    query = parse_qs(urlsplit(path).query)
    return json.dumps(dict(chamber=query["chamber"][0], members=[], axes=[],
                           types=query["types"][0], mode=query["mode"][0])).encode()


class MapExport(unittest.TestCase):
    def test_paths_and_page_agree(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp) / "build"
            export(root, 118, 118, fetch=fixture)
            self.assertEqual(len(list(root.rglob("*.json"))), 12)
            page = (root / "archive/spectrum.html").read_text()
            self.assertIn('data-first="118" data-last="118"', page)
            sets = page.split('data-maps="')[1].split('"')[0].split()
            self.assertEqual(sets[0], "passage")
            self.assertEqual(len(sets[1].split(",")), 7)
            for types in sets:
                for chamber in ("house", "senate"):
                    for mode in ("sign", "raw", "aligned"):
                        path = root / f"maps/{chamber}/{types}/118/{mode}.json"
                        data = json.loads(path.read_text())
                        self.assertEqual((data["chamber"], data["mode"], data["types"]),
                                         (chamber, mode, types))

    def test_rollover_includes_empty_first_maps_in_both_chambers(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp) / "build"
            export(root, 119, 120, fetch=fixture)
            self.assertIn('data-last="120"', (root / "archive/spectrum.html").read_text())
            for chamber in ("house", "senate"):
                for congress in (119, 120):
                    path = root / f"maps/{chamber}/passage/{congress}/aligned.json"
                    self.assertEqual(json.loads(path.read_bytes())["members"], [])

    def test_failed_export_does_not_publish_page(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp) / "build"
            with self.assertRaises(ValueError):
                export(root, 118, 118, fetch=lambda path: fixture(path) if "?" not in path else b"{}")
            self.assertFalse((root / "archive/spectrum.html").exists())
