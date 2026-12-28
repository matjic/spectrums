from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from scripts import cloudflare_site


class DirectAssets(unittest.TestCase):
    def test_rollover_copies_default_maps_only(self):
        with TemporaryDirectory() as tmp:
            data, site = Path(tmp) / "data", Path(tmp) / "site"
            for chamber in ("house", "senate"):
                for congress in (106, 119, 120):
                    directory = data / "maps" / chamber / "passage" / str(congress)
                    directory.mkdir(parents=True)
                    for mode in ("sign", "raw"):
                        (directory / f"{mode}.json").write_text(str(congress))
            cloudflare_site.refresh_direct_assets(site, data)
            self.assertEqual(
                {str(path.relative_to(site)): path.read_text() for path in site.rglob("*.json")},
                {f"maps/{chamber}/passage/{congress}/sign.json": str(congress)
                 for chamber in ("house", "senate") for congress in (119, 120)},
            )
