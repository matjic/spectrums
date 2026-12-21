"""Copy spectrum group, passage neighbor and topic data into a static release."""

import json
from urllib.error import HTTPError
from urllib.parse import urlencode


def require_lists(body, keys, path):
    data = json.loads(body)
    if not isinstance(data, dict) or not all(isinstance(data.get(key), list) for key in keys):
        raise ValueError(f"Unexpected panel response for {path}")
    return body


def export(root, chamber, first, last, fetch):
    if last < 107:
        return
    query = urlencode(dict(chamber=chamber))
    directory = root / "panels" / chamber
    groups = directory / "groups"
    groups.mkdir(parents=True, exist_ok=True)
    catalog = f"/archive/spectrum/topics.json?{query}"
    (directory / "topics.json").write_bytes(
        require_lists(fetch(catalog), ("subjects", "measures"), catalog)
    )
    for period in range(max(first, 107), last + 1):
        path = f"/archive/groups/{period}?{query}"
        (groups / f"{period}.json").write_bytes(
            require_lists(fetch(path), ("committees", "leadership", "caucuses"), path)
        )
        passage = root / "maps" / chamber / "passage" / str(period) / "sign.json"
        members = json.loads(passage.read_bytes())["members"]
        neighbors = directory / "neighbors" / str(period)
        neighbors.mkdir(parents=True, exist_ok=True)
        for member in members:
            member_id = member["id"]
            if not isinstance(member_id, str) or not member_id.isascii() or not member_id.isalnum():
                raise ValueError(f"Unexpected member ID in {passage}: {member_id!r}")
            path = f"/archive/spectrum/{period}/neighbors/{member_id}?{query}"
            try:
                body = fetch(path)
            except HTTPError as error:
                if error.code != 404:
                    raise
                error.close()
                body = b"null"
            else:
                require_lists(body, ("neighbors",), path)
            (neighbors / f"{member_id}.json").write_bytes(body)
