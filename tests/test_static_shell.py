import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import parse_qs, urlsplit

from scripts.static_shell import export


def fixture(path):
    url = urlsplit(path)
    if url.query:
        filters = {key: values[0] for key, values in parse_qs(url.query).items()}
        return json.dumps(dict(filters, periods=[])).encode()
    if "." in url.path:
        return url.path.encode()
    return b'<html lang="en"><title>Spectrums</title></html>'


class StaticShell(unittest.TestCase):
    def test_export_preserves_assets_and_marks_public_pages(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, fixture)
            pages = {str(path.relative_to(root)) for path in root.rglob("*.html")}
            self.assertEqual(pages, {
                "index.html", "section-702/index.html", "archive/index.html",
                "archive/ideas/index.html", "archive/historical/index.html",
                "archive/spectrum/trends/index.html", "archive/spectrum/validation/index.html",
            })
            for page in pages:
                self.assertIn('<html data-static="1" lang="en">', (root / page).read_text())
            for asset in ("app.mjs", "style.css", "votes.csv", "evidence.csv", "case.json",
                          "features.json", "archive/spectrum/trends.json"):
                self.assertEqual((root / asset).read_bytes(), fixture("/" + asset))

    def test_validation_reports_each_have_a_distinct_path(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            export(root, fixture)
            for chamber in ("house", "senate"):
                for types in ("passage", "all"):
                    report = root / f"archive/spectrum/validation/{chamber}/{types}.json"
                    self.assertEqual(json.loads(report.read_text()), {
                        "chamber": chamber, "types": types, "periods": [],
                    })
