"""Export annual member counts and sparse roll choices for peer comparisons."""

import json
from urllib.parse import quote


def export(root, fetch):
    members = json.loads((root / "archive" / "members.json").read_bytes())
    directory = root / "archive" / "analysis"
    directory.mkdir(parents=True, exist_ok=True)
    for member in members:
        member_id = member["bioguide"]
        if not member_id.isascii() or not member_id.isalnum():
            raise ValueError(f"Invalid member ID {member_id!r}")
        body = fetch("/archive/analysis-export/" + quote(member_id, safe=""))
        payload = json.loads(body)
        if not isinstance(payload.get("years"), list) or any(
            not {"source_id", "yes_rolls", "no_rolls"} <= year.keys()
            for year in payload["years"]
        ):
            raise ValueError(f"Unexpected analysis payload for {member_id}")
        (directory / f"{member_id}.json").write_bytes(body)
