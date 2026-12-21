"""Export full Voteview records for each historical member in a chamber."""

import json
import re
from urllib.parse import urlencode


MEMBER_ID = re.compile(r"(?:[A-Z][0-9]{6}|icpsr--?[0-9]+)")


def export(root, chamber, first, last, fetch):
    for congress in range(first, min(last, 106) + 1):
        query = urlencode(dict(chamber=chamber, congress=congress))
        records = json.loads(fetch("/archive/historical/period.json?" + query))
        if not isinstance(records, dict) or not records:
            raise ValueError(f"Unexpected historical roster for {query}")
        directory = root / "archive" / "historical" / chamber / str(congress)
        directory.mkdir(parents=True, exist_ok=True)
        for member, record in records.items():
            if (not MEMBER_ID.fullmatch(member) or not isinstance(record, dict)
                    or record.get("chamber") != chamber or record.get("congress") != congress
                    or not isinstance(record.get("name"), str)
                    or not isinstance(record.get("rolls"), list)):
                raise ValueError(f"Unexpected historical record for {query}, member={member}")
            body = json.dumps(record, ensure_ascii=False, separators=(",", ":"))
            (directory / f"{member}.json").write_text(body, encoding="utf-8")
