"""Export public pages and their fixed assets from a running serve-db."""

import json
from urllib.parse import urlencode


PAGES = (
    "/", "/section-702", "/archive", "/archive/ideas", "/archive/historical",
    "/archive/spectrum/trends", "/archive/spectrum/validation",
)
ASSETS = (
    "style.css", "app.mjs", "records.mjs", "majority.mjs", "history.mjs",
    "topics.mjs", "groups.mjs", "neighbors.mjs", "roles.mjs", "roles.css",
    "analysis.mjs", "analysis.css", "case.json", "features.json",
    "votes.csv", "evidence.csv", "archive/spectrum/trends.json",
)


def export(root, fetch):
    """Write public shell files beneath root using fetch(path) -> bytes."""
    for asset in ASSETS:
        destination = root / asset
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(fetch("/" + asset))

    for chamber in ("house", "senate"):
        for types in ("passage", "all"):
            query = urlencode(dict(chamber=chamber, types=types))
            body = fetch("/archive/spectrum/validation.json?" + query)
            report = json.loads(body)
            if (
                report.get("chamber") != chamber
                or report.get("types") != types
                or not isinstance(report.get("periods"), list)
            ):
                raise ValueError(f"Unexpected validation report for {query}")
            destination = root / f"archive/spectrum/validation/{chamber}/{types}.json"
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(body)

    for route in PAGES:
        page = fetch(route)
        if b"<html " not in page:
            raise ValueError(f"Unexpected HTML for {route}")
        destination = root / route.lstrip("/") / "index.html"
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(page.replace(b"<html ", b'<html data-static="1" ', 1))
