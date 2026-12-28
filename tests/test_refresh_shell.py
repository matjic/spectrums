from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts.refresh_shell import build
from scripts.static_shell import PAGES


class RefreshShellTest(unittest.TestCase):
    def test_preserves_inventory_and_release_without_modifying_baseline(self):
        with TemporaryDirectory() as directory:
            baseline = Path(directory) / "baseline"
            output = Path(directory) / "updated"
            site = baseline / "site"
            inventory = 'data-maps="passage all" data-first="1" data-last="119"'
            for route in (*PAGES, "/archive/spectrum"):
                page = site / route.lstrip("/") / "index.html"
                page.parent.mkdir(parents=True, exist_ok=True)
                page.write_text(f'<html {inventory}></html>')
            manifest = '{"/archive/coverage.json":"update-base"}'
            (baseline / "manifest.json").write_text(manifest)
            (site / "archive/coverage.json").write_text("[]")
            template = b'<html lang="en"><script type="module">fetch("/archive/coverage.json")</script></html>'
            build(baseline, output, lambda route: template)
            updated = output / "site"
            spectrum = (updated / "archive/spectrum/index.html").read_text()
            self.assertIn(inventory, spectrum)
            self.assertIn('data-static="1"', spectrum)
            self.assertIn('dataFetch("/archive/coverage.json")', spectrum)
            self.assertIn(manifest, (updated / "cloudflare-data.mjs").read_text())
            self.assertEqual((updated / "archive/coverage.json").read_text(), "[]")
            self.assertEqual(page.read_text(), f'<html {inventory}></html>')
            self.assertTrue((updated / "topic-worker.mjs").is_file())
            with self.assertRaises(FileExistsError):
                build(baseline, output)
