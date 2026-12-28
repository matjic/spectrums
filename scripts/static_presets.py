"""Publish the README topic presets using the live spectrum responses."""

import json
from urllib.parse import urlencode

from scripts.export_maps import LAST_CONGRESS


PRESETS = {
    "health": {"area": "Health", "subjects": [], "all": False},
    "surveillance-privacy": {
        "area": "",
        "subjects": ["Intelligence activities, surveillance, classified information", "Right of privacy"],
        "all": False,
    },
}
CONGRESSES = range(107, LAST_CONGRESS + 1)
MODES = ("raw", "aligned", "sign")


def export(root, fetch):
    presets = []

    def save(path, body):
        target = root / path.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(body)

    for name, selection in PRESETS.items():
        # Keep the serialized key identical to topicFrom's JSON.stringify result.
        topic = json.dumps(selection, ensure_ascii=False, separators=(",", ":"))
        for chamber in ("house", "senate"):
            params = dict(chamber=chamber, types="passage", topic=topic)
            directory = f"/data/topics/presets/{name}/{chamber}"
            maps = {}
            for congress in CONGRESSES:
                modes = {}
                for mode in MODES:
                    query = urlencode(dict(params, congress=congress, mode=mode, coverage="all"))
                    body = fetch("/archive/spectrum.json?" + query)
                    snapshot = json.loads(body)
                    if (
                        not isinstance(snapshot, dict)
                        or snapshot.get("chamber") != chamber
                        or any(not isinstance(snapshot.get(key), list) for key in ("members", "axes"))
                    ):
                        raise ValueError(f"Unexpected preset map for {query}")
                    path = f"{directory}/{congress}/{mode}.json"
                    save(path, body)
                    modes[mode] = path
                maps[str(congress)] = modes

            query = urlencode(params)
            body = fetch("/archive/spectrum/history.json?" + query)
            rows = json.loads(body)
            if (
                not isinstance(rows, list)
                or len(rows) != len(CONGRESSES)
                or any(
                    not isinstance(row, dict)
                    or row.get("congress") != congress
                    or not isinstance(row.get("members"), list)
                    for congress, row in zip(CONGRESSES, rows)
                )
            ):
                raise ValueError(f"Unexpected preset history for {query}")
            history = f"{directory}/history.json"
            save(history, body)
            presets.append(dict(params, maps=maps, history=history))

    save("/data/topics/presets.json", json.dumps({"presets": presets}, ensure_ascii=False).encode("utf-8"))
