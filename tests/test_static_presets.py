import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import parse_qs, urlsplit

from scripts.static_presets import export


class StaticPresets(unittest.TestCase):
    def test_export_matches_readme_keys_and_preserves_full_responses(self):
        topics = {
            '{"area":"Health","subjects":[],"all":false}',
            '{"area":"","subjects":["Intelligence activities, surveillance, classified information","Right of privacy"],"all":false}',
        }
        congresses = range(107, 121)
        history = [dict(congress=congress, members=[{"id": "A"}, {"id": "B"}])
                   for congress in congresses]
        calls = []

        def map_response(chamber, congress, mode):
            return dict(chamber=chamber, congress=congress, mode=mode, axes=[], members=[])

        def fetch(url):
            calls.append(url)
            parsed = urlsplit(url)
            query = {key: values[0] for key, values in parse_qs(parsed.query).items()}
            self.assertEqual(query["types"], "passage")
            self.assertIn(query["topic"], topics)
            self.assertIn(query["chamber"], ("house", "senate"))
            if parsed.path == "/archive/spectrum/history.json":
                self.assertEqual(set(query), {"chamber", "types", "topic"})
                return json.dumps(history).encode()
            self.assertEqual(parsed.path, "/archive/spectrum.json")
            self.assertEqual(query["coverage"], "all")
            return json.dumps(map_response(query["chamber"], int(query["congress"]), query["mode"])).encode()

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, fetch)

            def read(url):
                self.assertTrue(url.startswith("/data/topics/"))
                return json.loads((root / url.lstrip("/")).read_text())

            presets = read("/data/topics/presets.json")["presets"]
            self.assertEqual(len(presets), 4)
            self.assertEqual({(p["chamber"], p["topic"]) for p in presets},
                             {(chamber, topic) for chamber in ("house", "senate") for topic in topics})
            for preset in presets:
                self.assertEqual(preset["types"], "passage")
                self.assertEqual(read(preset["history"]), history)
                self.assertEqual(set(preset["maps"]), {str(congress) for congress in congresses})
                for congress, modes in preset["maps"].items():
                    self.assertEqual(set(modes), {"aligned", "raw", "sign"})
                    for mode, url in modes.items():
                        self.assertEqual(read(url), map_response(preset["chamber"], int(congress), mode))

        self.assertEqual(len(calls), 4 * (len(congresses) * 3 + 1))
        self.assertEqual(len(set(calls)), len(calls))

    def test_invalid_snapshot_does_not_publish_manifest(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            with self.assertRaisesRegex(ValueError, "Unexpected preset map"):
                export(root, lambda _url: b"[]")
            self.assertFalse((root / "data/topics/presets.json").exists())
