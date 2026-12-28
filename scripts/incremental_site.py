"""Build an immutable data overlay for the newest indexed Congress."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import shutil
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.parse import urlencode

from scripts import cloudflare_site, export_maps, r2_data, static_history, static_ideas
from scripts import static_panels, static_presets, static_topic_data

CHAMBERS = ("house", "senate")
RELEASE = re.compile(r"update-[a-z0-9-]+")


def encoded(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


class Published:
    def __init__(self, base_data, base_site, releases, previous):
        self.base_data = base_data
        self.site = base_site
        self.releases = releases
        self.overlays = {}
        if previous:
            if not RELEASE.fullmatch(previous):
                raise ValueError("Invalid previous release ID")
            self.site = releases / previous / "site"
            self.overlays = json.loads((releases / previous / "manifest.json").read_bytes())

    def path(self, key):
        if key in self.overlays:
            release = self.overlays[key]
            return None if release is None else self.releases / release / "data" / key[1:]
        site_path = self.site / key[1:]
        return site_path if site_path.is_file() else self.base_data / key[1:]

    def read(self, key, default=None):
        path = self.path(key)
        if path is not None and path.is_file():
            return json.loads(path.read_bytes())
        if key in self.overlays and self.overlays[key] is not None:
            raise FileNotFoundError(path)
        return default

    def keys_under(self, prefix):
        directory = self.base_data / prefix.strip("/")
        keys = {"/" + path.relative_to(self.base_data).as_posix()
                for path in directory.rglob("*.json")}
        keys.update(key for key in self.overlays if key.startswith(prefix))
        return keys

    def prefetch(self, keys):
        # Local releases already have their files on disk.
        pass


def refresh_scope(previous, current, year, chambers):
    sessions = {(row["chamber"], row["year"]): row for row in current}
    prior = {(row["chamber"], row["year"]): row for row in previous}
    selected = {(chamber, year) for chamber in chambers}
    latest = max((row["year"] for row in previous), default=0)
    first_session = latest if latest % 2 else latest - 1
    if not prior or not first_session <= year <= latest + 1:
        raise ValueError("Refresh the latest Congress or advance one session at a time")
    for key in prior.keys() | sessions.keys() | selected:
        before, after = prior.get(key, {}), sessions.get(key, {})
        if key in selected:
            if (after.get("indexed", 0) < 1 or after["missing"] != 0
                    or after["imported"] != after["indexed"]
                    or after["imported"] < before.get("imported", 0)
                    or after["indexed"] < before.get("indexed", 0)
                    or (after.get("highest") or 0) < (before.get("highest") or 1)):
                raise ValueError(f"Source coverage is incomplete for {key}")
        elif key[1] == year and not before and all(
                after.get(field) == 0 for field in ("imported", "indexed", "missing")):
            # The other chamber can have an empty index on opening day.
            continue
        elif any(before.get(field) != after.get(field) for field in ("imported", "indexed", "missing")):
            raise ValueError(f"Coverage changed outside the requested update for {key}")
    dates = {year}
    for key in selected:
        action_date = sessions[key].get("latest_vote")
        if action_date:
            dates.add(int(action_date[:4]))
    return dates


def only_period(fetch, path, params, congress):
    rows = json.loads(fetch(path + "?" + urlencode(dict(params, congress=congress))))
    if len(rows) != 1 or rows[0]["congress"] != congress:
        raise ValueError(f"Expected only Congress {congress} from {path}")
    return rows[0]


def merge_period(rows, row):
    congress = row["congress"]
    if rows and any(point["congress"] == congress for point in rows):
        return [row if point["congress"] == congress else point for point in rows]
    if rows and rows[-1]["congress"] == congress - 1:
        return rows + [row]
    raise ValueError(f"Missing or out-of-order base history for Congress {congress}")


def update_history(published, write, chamber, types, congress, fetch):
    row = only_period(fetch, "/archive/spectrum/history.json", dict(chamber=chamber, types=types), congress)
    members = row.pop("members")
    prefix = f"/data/history/{chamber}/{types}"
    year = str(congress)
    totals = published.read(prefix + "/totals.json")
    write(prefix + "/totals.json", merge_period(totals, row))
    buckets = [{} for _ in range(128)]
    for member in members:
        member_id = member["id"]
        buckets[static_history.member_bucket(member_id)].setdefault(member_id, member)
    # On rollover no career has an existing point to remove for this Congress.
    replacing = totals[-1]["congress"] >= congress
    indexes = [i for i, bucket in enumerate(buckets) if bucket or replacing]
    published.prefetch(f"{prefix}/members/{index}.json" for index in indexes)
    for index in indexes:
        incoming = buckets[index]
        key = f"{prefix}/members/{index}.json"
        careers = published.read(key)
        if careers is None and not incoming:
            continue
        careers = careers or {}
        for career in careers.values():
            career.pop(year, None)
        for member_id, record in incoming.items():
            careers.setdefault(member_id, {})[year] = record
        write(key, {member_id: career for member_id, career in careers.items() if career})


def update_presets(published, write, presets, chamber, congress, fetch):
    for preset in presets["presets"]:
        if preset["chamber"] != chamber:
            continue
        params = {key: preset[key] for key in ("chamber", "types", "topic")}
        directory = preset["history"].rsplit("/", 1)[0]
        paths = preset["maps"].setdefault(str(congress), {})
        for mode in static_presets.MODES:
            snapshot = json.loads(fetch("/archive/spectrum.json?" + urlencode(
                dict(params, congress=congress, mode=mode, coverage="all"))))
            if snapshot.get("chamber") != chamber or not all(
                isinstance(snapshot.get(key), list) for key in ("members", "axes")
            ):
                raise ValueError(f"Invalid {chamber} preset snapshot")
            write(paths.setdefault(mode, f"{directory}/{congress}/{mode}.json"), snapshot)
        history = published.read(preset["history"])
        row = only_period(fetch, "/archive/spectrum/history.json", params, congress)
        write(preset["history"], merge_period(history, row))


def update_validation(published, write, chamber, congress, fetch):
    for types in ("passage", "all"):
        path = f"/archive/spectrum/validation/{chamber}/{types}.json"
        query = urlencode(dict(chamber=chamber, types=types, congress=congress))
        recent = json.loads(fetch("/archive/spectrum/validation.json?" + query))
        if (recent.get("chamber"), recent.get("types")) != (chamber, types):
            raise ValueError("Unexpected validation selection")
        row, = recent["periods"]
        if row["congress"] != congress:
            raise ValueError("Unexpected validation Congress")
        report = published.read(path)
        report["periods"] = merge_period(report["periods"], row)
        write(path, report)


def update_archive(published, write, scratch, year, dates, congress, fetch):
    roster = json.loads(fetch("/archive/members.json"))
    previous_roster = {member["bioguide"] for member in published.read("/archive/members.json")}
    if not previous_roster.issubset(member["bioguide"] for member in roster):
        raise ValueError("Previously published members are missing from the roster")
    current = set()
    for member in roster:
        member_id = member["bioguide"]
        if not re.fullmatch(r"[A-Z]\d{6}", member_id):
            raise ValueError(f"Invalid member ID: {member_id}")
        if member_id not in previous_roster or any(
                term["start_date"][:4] <= str(max(dates)) and term["end_date"][:4] >= str(min(dates))
                for term in member["terms"]):
            current.add(member_id)
        if member_id not in previous_roster:
            write(f"/archive/roles/{member_id}.json", json.loads(fetch(f"/archive/roles/{member_id}")))
    write("/archive/members.json", roster)
    tables = {date: published.read(f"/rolls/modern/{date}.json", {"members": {}, "rolls": []})
              for date in dates}
    affected = current | {member for table in tables.values() for member in table["members"]}
    old_bills = {roll["bill"]["id"] for table in tables.values() for roll in table["rolls"]
                 if roll["congress"] == congress and roll.get("bill")}
    bill_ids = set()
    published.prefetch(f"/archive/{kind}/{member}.json" for member in affected
                       for kind in ("records", "analysis"))
    manifests = {member: published.read(f"/archive/records/{member}.json", {}) for member in affected}
    indexed = {chamber: set() for chamber in CHAMBERS}
    for date in sorted(dates):
        files = []
        for member in sorted(affected):
            manifest = manifests[member]
            rows = json.loads(fetch(f"/archive/records/{member}?year={date}"))
            if any(row["action_date"][:4] != str(date) for row in rows):
                raise ValueError(f"Unexpected member records for {member} in {date}")
            if rows:
                path = scratch / "records" / member / f"{date}.json"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(encoded(rows))
                files.append(path)
                bill_ids.update(row["bill"]["id"] for row in rows if row.get("bill"))
            counts = manifest.get(str(date), {})
            if not counts:
                counts = Counter(row["kind"] for row in published.read(
                    f"/archive/statements/{member}/{date}.json", []))
            counts["Vote"] = len(rows)
            if any(counts.values()):
                manifest[str(date)] = counts
            else:
                manifest.pop(str(date), None)
        path = scratch / f"rolls-{date}.json"
        r2_data.compact((files, False, path))
        table = json.loads(path.read_bytes())
        for roll in table["rolls"]:
            if roll["congress"] == congress and roll["session"] == 2 - year % 2:
                indexed[roll["chamber"]].add(roll["number"])
        write(f"/rolls/modern/{date}.json", table)

    for member in sorted(affected):
        write(f"/archive/records/{member}.json", manifests[member])
        key = f"/archive/analysis/{member}.json"
        previous = published.read(key, {"years": []})["years"]
        recent = json.loads(fetch(f"/archive/analysis-export/{member}?year={year}"))["years"]
        if any(part["year"] != year for part in recent):
            raise ValueError(f"Unexpected analysis year for {member}")
        rows = [part for part in previous if part["year"] != year] + recent
        rows.sort(key=lambda part: (part["year"], part["chamber"], part["party"]))
        write(key, {"years": rows})

    published.prefetch(f"/archive/bills/{bill_id}.json" for bill_id in bill_ids | old_bills)
    for bill_id in sorted(bill_ids | old_bills):
        key = f"/archive/bills/{bill_id}"
        try:
            body = fetch(key)
        except HTTPError as error:
            if error.code != 404:
                raise
            error.close()
            write(key + ".json", None)
        else:
            write(key + ".json", json.loads(body))
    return indexed


def build(output, published, year, chambers=CHAMBERS, fetch=export_maps.read, *,
          if_new_rolls=False, refresh_ideas=True):
    release = output.name
    if not RELEASE.fullmatch(release):
        raise ValueError("Release ID must match update-[a-z0-9-]+")
    if output.exists():
        raise FileExistsError(output)
    coverage = json.loads(fetch("/archive/coverage.json"))
    previous_coverage = published.read("/archive/coverage.json")
    dates = refresh_scope(previous_coverage, coverage, year, chambers)
    if if_new_rolls:
        previous_total = sum(row["imported"] for row in previous_coverage)
        if sum(row["imported"] for row in coverage) == previous_total:
            print("No new rolls in the selected sessions", flush=True)
            return
    congress = (year - 1789) // 2 + 1
    manifest = published.overlays.copy()
    with TemporaryDirectory(prefix=f".{release}-", dir=output.parent) as temporary:
        stage = Path(temporary) / "release"
        data = stage / "data"
        data.mkdir(parents=True)
        scratch = Path(temporary) / "scratch"

        def write(key, value):
            path = data / key[1:]
            previous = published.read(key)
            if previous == value:
                path.unlink(missing_ok=True)
                if key in published.overlays:
                    manifest[key] = published.overlays[key]
                else:
                    manifest.pop(key, None)
            elif value is None:
                path.unlink(missing_ok=True)
                manifest[key] = None
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(encoded(value))
                manifest[key] = release

        # One chamber may vote first. Publish empty maps for the other chamber
        # so every selection works as soon as the new Congress becomes visible.
        rollover = max(row["year"] for row in previous_coverage) < 1787 + 2 * congress
        map_chambers = CHAMBERS if rollover else chambers
        print(f"Building Congress {congress} maps and histories for {', '.join(map_chambers)}", flush=True)
        period = scratch / "period"
        sets = export_maps.export(period, congress, congress, True, fetch, chambers=map_chambers)
        presets = published.read("/data/topics/presets.json")
        for chamber in map_chambers:
            static_panels.export(period, chamber, congress, congress, fetch)
            static_topic_data.export(period, chamber, congress, congress, fetch)
            for types in sets:
                update_history(published, write, chamber, types, congress, fetch)
            update_presets(published, write, presets, chamber, congress, fetch)
            update_validation(published, write, chamber, congress, fetch)
            prefix = f"/panels/{chamber}/neighbors/{congress}/"
            for key in published.keys_under(prefix):
                if not (period / key[1:]).exists():
                    write(key, None)
        write("/data/topics/presets.json", presets)
        period_files = sorted(period.rglob("*.json"))
        published.prefetch("/" + path.relative_to(period).as_posix() for path in period_files)
        for path in period_files:
            write("/" + path.relative_to(period).as_posix(), json.loads(path.read_bytes()))

        print(f"Building member records for {', '.join(map(str, sorted(dates)))}", flush=True)
        indexed = update_archive(published, write, scratch, year, dates, congress, fetch)
        for row in coverage:
            if row["year"] == year and row["chamber"] in chambers:
                represented = indexed[row["chamber"]] | set(row["no_choice_rolls"])
                if len(represented) != row["imported"] or max(represented, default=0) != row["highest"]:
                    raise ValueError(f"Member records do not match coverage for {row['chamber']} {year}")
        write("/archive/coverage.json", coverage)

        if refresh_ideas:
            print("Refreshing modern bill search", flush=True)
            ideas = scratch / "ideas"
            static_ideas.export(ideas, fetch)
            prefix = "/archive/ideas/data/"
            old_ideas = published.keys_under(prefix)
            idea_files = sorted(ideas.rglob("*.json"))
            published.prefetch(old_ideas | {"/" + path.relative_to(ideas).as_posix() for path in idea_files})
            for key in old_ideas:
                if not (ideas / key[1:]).exists():
                    write(key, None)
            for path in idea_files:
                write("/" + path.relative_to(ideas).as_posix(), json.loads(path.read_bytes()))
        else:
            write("/archive/ideas/data/members.json", json.loads(fetch("/_static/ideas/members")))

        if coverage != json.loads(fetch("/archive/coverage.json")):
            raise ValueError("Source coverage changed during export")
        site = stage / "site"
        shutil.copytree(published.site, site)
        cloudflare_site.refresh_direct_assets(site, data)
        cloudflare_site.write_router(site / "cloudflare-data.mjs", manifest)
        archive = fetch("/archive").decode()
        if "<html " not in archive:
            raise ValueError("Unexpected archive page")
        archive = archive.replace("<html ", '<html data-static="1" ', 1)
        (site / "archive/index.html").write_text(cloudflare_site.route_fetches(archive, html=True))
        (stage / "manifest.json").write_bytes(encoded(manifest))
        stage.rename(output)
    print(f"{sum(value == release for value in manifest.values()):,} R2 objects in {release}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory named update-ID")
    parser.add_argument("--base-data", type=Path, required=True, help="local R2 staging directory for v1")
    parser.add_argument("--base-site", type=Path, required=True, help="Cloudflare static assets directory for v1")
    parser.add_argument("--year", type=int, required=True, help="session year to refresh")
    parser.add_argument("--chamber", choices=CHAMBERS, action="append")
    parser.add_argument("--previous", help="previously shipped update ID in OUTPUT's parent directory")
    parser.add_argument("--if-new-rolls", action="store_true", help="skip a build when roll counts have not grown")
    args = parser.parse_args()
    published = Published(args.base_data, args.base_site, args.output.parent, args.previous)
    build(args.output, published, args.year, tuple(dict.fromkeys(args.chamber or CHAMBERS)),
          if_new_rolls=args.if_new_rolls)
