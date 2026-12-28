"""Rebuild static pages and modules against an unchanged Cloudflare data baseline."""
import argparse
import json
from pathlib import Path
import re
from shutil import copytree
from tempfile import TemporaryDirectory

from scripts import cloudflare_site, export_maps, static_shell


def build(baseline, output, fetch=export_maps.read):
    if output.exists():
        raise FileExistsError(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=output.parent) as temp:
        stage = Path(temp) / "release"
        copytree(baseline, stage)
        site = stage / "site"
        manifest = json.loads((stage / "manifest.json").read_bytes())
        cloudflare_site.write_router(site / "cloudflare-data.mjs", manifest)
        spectrum = "/archive/spectrum"
        for route in (*static_shell.PAGES, spectrum):
            target = site / route.lstrip("/") / "index.html"
            attributes = 'data-static="1"'
            if route == spectrum:
                # Preserve the exact map subsets and range present in the baseline.
                match = re.search(r'data-maps="[^"]+" data-first="\d+" data-last="\d+"', target.read_text())
                if not match:
                    raise ValueError("No map inventory in the published spectrum page")
                attributes += " " + match.group()
            page = fetch(route).decode()
            if "<html " not in page or "<!--nav-->" in page:
                raise ValueError(f"Expected rendered HTML at {route}")
            page = page.replace("<html ", f"<html {attributes} ", 1)
            target.write_text(cloudflare_site.route_fetches(page, html=True))
        source = Path(__file__).resolve().parents[1] / "src"
        for path in (*source.glob("*.mjs"), *source.glob("*.css")):
            text = path.read_text()
            if path.suffix == ".mjs":
                text = cloudflare_site.route_fetches(text, html=False)
            (site / path.name).write_text(text)
        stage.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build(args.baseline, args.output)
