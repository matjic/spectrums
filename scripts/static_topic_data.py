"""Export the roll and cast data used by browser-side custom spectrum fits."""

import json
from urllib.parse import urlencode


def pack_votes(value):
    """One character per roll instead of allocating a JS array for every cast."""
    order = sorted(value["bills"], key=lambda bill: (bill["year"], bill["number"]))
    positions = {bill["version_id"]: index for index, bill in enumerate(order)}
    for member in value["people"]:
        line = ["."] * len(order)
        for version, metadata, choice in member.pop("casts"):
            # Keep nonbinary records for party switches. A dot means no record.
            offset = 1 if choice in ("Aye", "Yea") else 2 if choice in ("Nay", "No") else 0
            position = positions[version]
            if line[position] != "." or metadata < 0 or metadata >= len(member["metadata"]):
                raise ValueError(f"Unexpected cast for {member['id']} on {version}")
            line[position] = chr(65 + metadata * 3 + offset)
        member["votes"] = "".join(line)
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def export(root, chamber, first, last, fetch):
    if chamber not in ("house", "senate") or first > last:
        raise ValueError("Unexpected topic data selection")
    directory = root / "data" / "topics" / chamber
    directory.mkdir(parents=True, exist_ok=True)
    for congress in range(first, last + 1):
        query = urlencode(dict(chamber=chamber, congress=congress))
        data = fetch("/archive/spectrum/topic-data.json?" + query)
        value = json.loads(data)
        if not isinstance(value, dict) or any(
            not isinstance(value.get(key), list) for key in ("bills", "people", "roster")
        ):
            raise ValueError(f"Unexpected topic data for {query}")
        (directory / f"{congress}.json").write_bytes(pack_votes(value))
