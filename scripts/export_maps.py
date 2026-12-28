"""Export precomputed map responses from a local serve-db build into a fresh directory."""

import argparse
import gzip
import itertools
import json
from pathlib import Path
import re
from urllib.parse import urlencode
from urllib.request import urlopen


LAST_CONGRESS = 120


def read(path):
    with urlopen("http://127.0.0.1:3000" + path, timeout=600) as response:
        return response.read()


def export(root, first, last, exhaustive=False, fetch=read, *, resume=False,
           chambers=("house", "senate")):
    page = fetch("/archive/spectrum").decode()
    kinds = re.findall(r'<input type="checkbox" value="([a-z]+)"', page)
    if len(set(kinds)) != 7 or len(kinds) != 7 or 'published.maps' not in page:
        raise ValueError("Unexpected spectrum page. Rebuild serve-db before exporting.")
    sets = ["passage", ",".join(kinds)]
    if exhaustive:
        sets = [",".join(s) for n in range(1, len(kinds) + 1)
                for s in itertools.combinations(kinds, n)]
    root.mkdir(parents=True, exist_ok=resume)
    count = total = largest = 0
    for types in sets:
        for chamber in chambers:
            for period in range(first, last + 1):
                directory = root / "maps" / chamber / types / str(period)
                directory.mkdir(parents=True, exist_ok=resume)
                for mode in ("sign", "raw", "aligned"):
                    query = urlencode(dict(congress=period, mode=mode, chamber=chamber,
                                           coverage="all", types=types))
                    destination = directory / f"{mode}.json"
                    if resume and destination.is_file():
                        count += 1
                        continue
                    body = fetch("/archive/spectrum.json?" + query)
                    data = json.loads(body)
                    if data.get("chamber") != chamber or not all(
                        isinstance(data.get(key), list) for key in ("members", "axes")
                    ):
                        raise ValueError(f"Unexpected snapshot for {query}")
                    temporary = destination.with_suffix(".tmp")
                    temporary.write_bytes(body)
                    temporary.replace(destination)
                    size = len(gzip.compress(body, compresslevel=6))
                    total += size
                    largest = max(largest, size)
                    count += 1
            print(f"{chamber} {types} complete", flush=True)
    # Publish the page last so an interrupted run cannot advertise missing maps.
    attributes = f'data-maps="{" ".join(sets)}" data-first="{first}" data-last="{last}"'
    (root / "archive").mkdir(exist_ok=resume)
    (root / "archive/spectrum.html").write_text(page.replace("<html ", f"<html {attributes} ", 1))
    print(f"{count} maps, estimated gzip bytes for newly written maps: total {total}, largest {largest}")
    return sets


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--first", type=int, default=107)
    parser.add_argument("--last", type=int, default=LAST_CONGRESS)
    parser.add_argument("--all-subsets", action="store_true")
    args = parser.parse_args()
    if not 1 <= args.first <= args.last <= LAST_CONGRESS:
        parser.error(f"Expected 1 <= first <= last <= {LAST_CONGRESS}")
    export(args.output, args.first, args.last, args.all_subsets)
