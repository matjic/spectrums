"""Export bill details, voter choices and partitioned bill search data."""

import json
import re
from collections import defaultdict
from urllib.parse import urlencode


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")


def bucket(value):
    # The browser applies the same partition to each normalized lookup key.
    prefix = re.match(r"[a-z0-9]{1,2}", value)
    return prefix.group() if prefix else "_"


def export(root, fetch):
    data = root / "archive" / "ideas" / "data"
    write_json(data / "members.json", json.loads(fetch("/_static/ideas/members")))
    numbers = defaultdict(list)
    words = defaultdict(set)
    postings = defaultdict(list)
    cards = []
    congress_number = None
    chunk = 0
    after = ""
    while page := json.loads(fetch("/_static/ideas/bills?" + urlencode({"after": after}))):
        for bill in page:
            bill_id = bill["id"]
            if not re.fullmatch(r"[0-9]+-[a-z]+-[0-9]+", bill_id):
                raise ValueError(f"Unexpected bill ID: {bill_id!r}")
            if bill_id <= after:
                raise ValueError(f"Bill export cursor is out of order: {bill_id!r}")
            after = bill_id
            congress, kind, number = bill_id.split("-")
            if congress_number != int(congress) or len(cards) == 256:
                if cards:
                    write_json(data / "catalog" / f"{congress_number}-{chunk}.json", cards)
                chunk = chunk + 1 if congress_number == int(congress) else 0
                congress_number = int(congress)
                cards = []
            position = chunk * 256 + len(cards)
            if position >= 1_000_000:
                raise ValueError(f"Bill search index capacity exceeded for Congress {congress_number}")
            row = congress_number * 1_000_000 + position
            cards.append({key: bill[key] for key in ("id", "title", "area")})
            for key in {congress + kind + number, kind + number}:
                numbers[key].append(row)
            lexemes = defaultdict(int)
            for word, (stems, frequency) in bill.pop("keywords").items():
                words[word].update(stems)
                for stem in stems:
                    lexemes[stem] += frequency
            for stem, frequency in lexemes.items():
                postings[stem].append([row, frequency])
            choices = [vote.pop("choices") for vote in bill["votes"]]
            if any(choices):
                write_json(data / "choices" / f"{bill_id}.json", choices)
                bill["has_choices"] = True
            write_json(data / "bills" / f"{bill_id}.json", bill)

    if cards:
        write_json(data / "catalog" / f"{congress_number}-{chunk}.json", cards)
    for family, entries in (("numbers", numbers), ("words", words), ("postings", postings)):
        partitions = defaultdict(dict)
        for key, values in entries.items():
            partitions[bucket(key)][key] = sorted(values)
        for prefix, contents in partitions.items():
            write_json(data / family / f"{prefix}.json", contents)
