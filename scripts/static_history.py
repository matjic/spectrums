"""Split the spectrum history API response into chamber totals and member careers."""

from collections import defaultdict
import json
import re
from urllib.parse import urlencode


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")


def member_bucket(member_id):
    bucket = 0
    for character in member_id:
        bucket = (31 * bucket + ord(character)) % 128
    return bucket


def export(root, chamber, types, fetch):
    if chamber not in ("house", "senate") or not re.fullmatch(r"[a-z]+(?:,[a-z]+)*", types):
        raise ValueError("Unexpected spectrum history selection")
    query = urlencode(dict(chamber=chamber, types=types))
    periods = json.loads(fetch("/archive/spectrum/history.json?" + query))
    if not isinstance(periods, list):
        raise ValueError(f"Unexpected spectrum history for {query}")

    totals = []
    careers = defaultdict(dict)
    for period in periods:
        congress = period["congress"]
        totals.append({key: value for key, value in period.items() if key != "members"})
        for member in period["members"]:
            member_id = member["id"]
            if not re.fullmatch(r"[A-Za-z0-9_-]+", member_id):
                raise ValueError(f"Unexpected history member ID: {member_id!r}")
            # The live API uses the first record if a member has multiple entries.
            careers[member_id].setdefault(congress, member)

    directory = root / "data" / "history" / chamber / types
    members = directory / "members"
    members.mkdir(parents=True, exist_ok=True)
    buckets = [{} for _ in range(128)]
    for member_id, career in careers.items():
        buckets[member_bucket(member_id)][member_id] = career
    for bucket, rows in enumerate(buckets):
        write_json(members / f"{bucket}.json", rows)
    write_json(directory / "totals.json", totals)
