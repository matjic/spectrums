"""Refresh modern map evidence from the active checkpoint without refitting scores."""
from itertools import combinations
import json
from shutil import copyfile

from scripts import cloudflare_site, export_maps, incremental_site


def update(snapshot, bills):
    def find(row):
        bill = bills[row["year"], row["number"]]
        if bill["url"] != row["url"]:
            raise ValueError(f"Roll URL mismatch for {row['url']}")
        return bill

    changed = False
    for axis in snapshot["axes"]:
        for pole in ("negative", "positive"):
            for row in axis[pole]:
                bill = find(row)
                if row.get("vp") != bill.get("vp"):
                    raise ValueError(f"VP mismatch for {row['url']}")
                for field in ("ayes", "noes", "member_tie"):
                    value = bill["details"].get(field)
                    if row["details"].get(field) != value:
                        row["details"][field] = value
                        changed = True
    for vp in snapshot.get("vice_presidents", []):
        for roll in vp["rolls"]:
            bill = find(roll)
            if (bill["vp_choice"] != roll["choice"] or not bill["details"].get("member_tie")
                    or bill["vp"] != vp["name"] + " · " + roll["choice"]):
                raise ValueError(f"Unverified VP vote for {roll['url']}")
            for field in ("measure", "details"):
                if roll.get(field) != bill[field]:
                    roll[field] = bill[field]
                    changed = True
    return changed


def build(output, published, fetch=export_maps.read):
    manifest = published.overlays.copy()
    presets = published.read("/data/topics/presets.json")["presets"]
    kinds = ("passage", "amendment", "resolution", "procedure", "nomination", "veto", "other")
    subsets = [",".join(s) for n in range(1, len(kinds)+1) for s in combinations(kinds, n)]
    output.mkdir()

    def write(key, data):
        path = output / "data" / key[1:]
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(incremental_site.encoded(data))
        manifest[key] = output.name

    for chamber in ("senate", "house"):
        for congress in range(107, 120):
            print(f"progress|Updating {chamber} tallies for Congress {congress}", flush=True)
            raw = json.loads(fetch(f"/archive/spectrum/topic-data.json?chamber={chamber}&congress={congress}"))
            bills = {(b["year"], b["number"]): b for b in raw["bills"]}
            key = f"/data/topics/{chamber}/{congress}.json"
            topics = published.read(key)
            if len(bills) != len(topics["bills"]) or len(bills) != len(raw["bills"]):
                raise ValueError(f"Roll inventory mismatch for {key}")
            changed = False
            for row in topics["bills"]:
                source = bills[row["year"], row["number"]]
                if source["url"] != row["url"] or source.get("vp") != row.get("vp"):
                    raise ValueError(f"Topic roll mismatch for {row['url']}")
                if row["details"] != source["details"]:
                    row["details"] = source["details"]
                    changed = True
            if changed:
                write(key, topics)
            keys = [f"/maps/{chamber}/{types}/{congress}/{mode}.json"
                    for types in subsets for mode in ("raw", "sign", "aligned")]
            for preset in presets:
                if preset["chamber"] == chamber:
                    keys.extend(preset["maps"][str(congress)].values())
            published.prefetch(keys)
            for key in keys:
                snapshot = published.read(key)
                if update(snapshot, bills):
                    write(key, snapshot)
    (output / "manifest.json").write_bytes(incremental_site.encoded(manifest))
    site = output / "site"
    (site / "archive").mkdir(parents=True)
    copyfile(published.site / "archive/index.html", site / "archive/index.html")
    cloudflare_site.write_router(site / "cloudflare-data.mjs", manifest)
