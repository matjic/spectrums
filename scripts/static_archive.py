"""Export the public member archive from a local serve-db snapshot."""

import json
from collections import Counter, defaultdict
from urllib.error import HTTPError
from urllib.parse import quote


def export(root, fetch):
    """Write the archive data and return the roster's Bioguide IDs."""
    def write(path, body):
        target = root / path.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(body)

    def save(path, expected, *, keyed=False, store=True):
        body = fetch(path)
        data = json.loads(body)
        if not isinstance(data, expected):
            raise ValueError(f"Unexpected archive response for {path}")
        if store:
            write(path + (".json" if keyed else ""), body)
        return data

    members = save("/archive/members.json", list)
    save("/archive/coverage.json", list)
    member_ids = [member["bioguide"] for member in members]
    bill_ids = set()

    for member_id in member_ids:
        key = quote(member_id, safe="")
        records = save(f"/archive/records/{key}", list, store=False)
        statements = save(f"/archive/statements/{key}", list, store=False)
        partitions = defaultdict(lambda: {"records": [], "statements": []})
        for record in records:
            year = (record.get("action_date") or "")[:4] or "undated"
            partitions[year]["records"].append(record)
        for statement in statements:
            year = (statement.get("date") or "")[:4] or "undated"
            partitions[year]["statements"].append(statement)
        manifest = {}
        for year, partition in sorted(partitions.items(), reverse=True):
            counts = Counter(statement["kind"] for statement in partition["statements"])
            counts["Vote"] = len(partition["records"])
            manifest[year] = counts
            for name, rows in partition.items():
                if rows:
                    write(f"/archive/{name}/{key}/{year}.json",
                          json.dumps(rows, separators=(",", ":"), ensure_ascii=False).encode())
        write(f"/archive/records/{key}.json", json.dumps(manifest).encode())
        save(f"/archive/roles/{key}", dict, keyed=True)
        for record in records:
            bill = record.get("bill")
            if bill is not None:
                bill_ids.add(bill["id"])

    for bill_id in sorted(bill_ids):
        try:
            save(f"/archive/bills/{quote(bill_id, safe='')}", dict, keyed=True)
        except HTTPError as error:
            # A roll may identify a bill before its metadata has been imported.
            if error.code != 404:
                raise
            error.close()

    return member_ids
