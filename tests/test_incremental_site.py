from contextlib import redirect_stdout
from io import StringIO
from itertools import combinations
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from urllib.parse import parse_qs, urlsplit

from scripts.incremental_site import Published, build, merge_period, refresh_scope, update_archive
from scripts.publish_incremental import transfer
from scripts.static_history import member_bucket

MEMBER = "A000001"
ARCHIVE = "/archive/coverage.json"
KINDS = ("passage", "amendment", "resolution", "procedure", "nomination", "veto", "other")


def coverage(house, senate):
    return [dict(chamber=chamber, year=2026, imported=len(numbers), indexed=len(numbers),
                 highest=max(numbers), missing=0, no_choice_rolls=[], latest_vote="2026-12-22")
            for chamber, numbers in (("house", house), ("senate", senate))]


def write(root, key, value):
    path = root / key.lstrip("/")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value))


class IncrementalSiteTest(unittest.TestCase):
    def baseline(self, root):
        base, site = root / "v1-data", root / "v1-site"
        (site / "archive").mkdir(parents=True)
        (site / "archive/index.html").write_text("old site")
        published = Published(base, site, root, None)
        write(base, ARCHIVE, coverage([380], [316]))
        record = dict(bioguide=MEMBER, terms=[dict(start_date="2025-01-03", end_date="2027-01-03")])
        write(base, "/archive/members.json", [record])
        write(base, f"/archive/records/{MEMBER}.json", {"2024":{"Vote":5}, "2026":{"Vote":2}})
        write(base, "/data/topics/presets.json", {"presets":[]})
        write(base, "/rolls/house/7.json", {"rolls":[{"number":2}]})
        write(base, "/maps/house/passage/7/sign.json", {"members":["1801"]})
        write(base, "/panels/house/neighbors/119/B000002.json", {"neighbors":[]})
        for chamber in ("house", "senate"):
            for types in ("passage", "all"):
                write(site, f"/archive/spectrum/validation/{chamber}/{types}.json",
                      dict(chamber=chamber, types=types, periods=[{"congress":118},{"congress":119}]))
            for count in range(1, len(KINDS) + 1):
                for selection in combinations(KINDS, count):
                    prefix = f"/data/history/{chamber}/{','.join(selection)}"
                    write(base, prefix + "/totals.json",
                          [{"congress":7,"rolls":20}, {"congress":119,"rolls":1}])
                    write(base, prefix + f"/members/{member_bucket(MEMBER)}.json",
                          {MEMBER: {"119": {"id":MEMBER,"rolls":1}}})
        return base, site, published, record

    def test_only_new_period_is_requested_and_second_run_reuses_first(self):
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            base, site, published, record = self.baseline(root)
            house = list(range(380, 384))
            senate = list(range(316, 341))

            def fetch(path):
                url = urlsplit(path)
                query = {key: values[0] for key, values in parse_qs(url.query).items()}
                if url.path == "/archive/spectrum":
                    return Path("src/spectrum.html").read_bytes()
                if url.path == "/archive":
                    return Path("src/archive.html").read_bytes()
                if url.path in ("/archive/spectrum.json", "/archive/spectrum/history.json",
                                "/archive/spectrum/validation.json", "/archive/spectrum/topic-data.json"):
                    self.assertEqual(query["congress"], "119")
                if url.path == "/archive/spectrum.json":
                    value = dict(chamber=query["chamber"], members=[{"id":MEMBER}], axes=[])
                elif url.path == "/archive/spectrum/history.json":
                    value = [{"congress":119, "rolls":4, "members":[{"id":MEMBER,"rolls":4}]}]
                elif url.path == "/archive/spectrum/validation.json":
                    value = dict(chamber=query["chamber"], types=query["types"], periods=[{"congress":119,"new":True}])
                elif url.path == "/archive/spectrum/topic-data.json":
                    value = dict(bills=[], people=[], roster=[])
                elif url.path == "/archive/spectrum/topics.json":
                    value = dict(subjects=[], measures=[])
                elif url.path == "/archive/groups/119":
                    value = dict(committees=[], leadership=[], caucuses=[])
                elif url.path.startswith("/archive/spectrum/119/neighbors/"):
                    value = dict(neighbors=[])
                elif url.path == ARCHIVE:
                    value = coverage(house, senate)
                elif url.path == "/archive/members.json":
                    value = [record]
                elif url.path == f"/archive/records/{MEMBER}":
                    self.assertEqual(query["year"], "2026")
                    value = [
                        dict(chamber=chamber, congress=119, session=2, number=number,
                             action_date="2026-12-22", choice="Yea", bill=None)
                        for chamber, numbers in (("house",house),("senate",senate)) for number in reversed(numbers)
                    ]
                elif url.path == f"/archive/analysis-export/{MEMBER}":
                    self.assertEqual(query["year"], "2026")
                    value = {"years":[]}
                elif url.path == "/_static/ideas/bills":
                    value = []
                elif url.path == "/_static/ideas/members":
                    value = {MEMBER:"Example"}
                else:
                    self.fail(f"Unexpected export request {path}")
                return json.dumps(value).encode()

            first = root / "update-first"
            with redirect_stdout(StringIO()):
                build(first, published, 2026, fetch=fetch)
            new = Published(base, site, root, first.name)
            self.assertEqual(json.loads((new.site / ARCHIVE.lstrip("/")).read_bytes()),
                             coverage(house, senate))
            self.assertEqual(new.read("/rolls/modern/2026.json")["rolls"][0]["number"], 383)
            self.assertEqual(len(new.read("/rolls/modern/2026.json")["rolls"]), 29)
            self.assertEqual(new.read("/rolls/house/7.json"), {"rolls":[{"number":2}]})
            self.assertEqual(new.read("/maps/house/passage/7/sign.json"), {"members":["1801"]})
            self.assertEqual(new.read("/data/history/house/passage/totals.json")[0], {"congress":7,"rolls":20})
            self.assertEqual(new.read(f"/archive/records/{MEMBER}.json"),
                             {"2024":{"Vote":5}, "2026":{"Vote":29}})
            self.assertIsNone(new.overlays["/panels/house/neighbors/119/B000002.json"])
            self.assertFalse((first / "data/rolls/house").exists())
            self.assertFalse((first / "data/maps/house/passage/7").exists())

            second = root / "update-second"

            def no_bill_search(path):
                self.assertNotEqual(urlsplit(path).path, "/_static/ideas/bills")
                return fetch(path)

            with redirect_stdout(StringIO()):
                build(second, new, 2026, fetch=no_bill_search, refresh_ideas=False)
            self.assertEqual(json.loads((second / "manifest.json").read_bytes()), new.overlays)
            self.assertEqual(list((second / "data").rglob("*.json")), [])

            def check_only(path):
                self.assertEqual(path, ARCHIVE)
                return fetch(path)

            skipped = root / "update-skipped"
            with redirect_stdout(StringIO()):
                build(skipped, new, 2026, fetch=check_only, if_new_rolls=True)
            self.assertFalse(skipped.exists())

    def test_first_roll_adds_congress_for_both_chambers_and_second_chamber_reuses_it(self):
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            base, site, published, record = self.baseline(root)
            presets = []
            for chamber in ("house", "senate"):
                prefix = f"/data/topics/presets/health/{chamber}"
                presets.append(dict(chamber=chamber, types="passage", topic="health",
                                    maps={"119": {"sign": prefix + "/119/sign.json"}},
                                    history=prefix + "/history.json"))
                write(base, prefix + "/history.json", [{"congress":119}])
            write(base, "/data/topics/presets.json", {"presets":presets})
            newcomer = dict(bioguide="B000002", terms=[dict(start_date="2027-01-03", end_date="2029-01-03")])
            rows = coverage([380], [316])
            choices = {}

            def fetch(path):
                url = urlsplit(path)
                query = {key: values[0] for key, values in parse_qs(url.query).items()}
                chamber = query.get("chamber")
                members = [{"id": choices[chamber]}] if chamber in choices else []
                if "congress" in query:
                    self.assertEqual(query["congress"], "120")
                if url.path == "/archive/spectrum":
                    return Path("src/spectrum.html").read_bytes()
                if url.path == "/archive":
                    return Path("src/archive.html").read_bytes()
                if url.path == "/archive/spectrum.json":
                    value = dict(chamber=chamber, members=members, axes=[])
                elif url.path == "/archive/spectrum/history.json":
                    value = [dict(congress=120, rolls=len(members), members=members)]
                elif url.path == "/archive/spectrum/validation.json":
                    value = dict(chamber=chamber, types=query["types"], periods=[{"congress":120}])
                elif url.path == "/archive/spectrum/topic-data.json":
                    value = dict(bills=[], people=[], roster=members)
                elif url.path == "/archive/spectrum/topics.json":
                    value = dict(subjects=[], measures=[])
                elif url.path == "/archive/groups/120":
                    value = dict(committees=[], leadership=[], caucuses=[])
                elif url.path.startswith("/archive/spectrum/120/neighbors/"):
                    value = dict(neighbors=[])
                elif url.path == ARCHIVE:
                    value = rows
                elif url.path == "/archive/members.json":
                    value = [record, newcomer]
                elif url.path == "/archive/roles/B000002":
                    value = {"roles":[]}
                elif url.path.startswith("/archive/records/"):
                    self.assertEqual(query["year"], "2027")
                    value = [dict(chamber=name, congress=120, session=1, number=1,
                                  action_date="2027-01-03", choice="Yea", bill=None)
                             for name, member in choices.items() if url.path.endswith(member)]
                elif url.path.startswith("/archive/analysis-export/"):
                    self.assertEqual(query["year"], "2027")
                    value = {"years":[]}
                elif url.path == "/_static/ideas/members":
                    value = {MEMBER:"Example", "B000002":"New"}
                else:
                    self.fail(f"Unexpected export request {path}")
                return json.dumps(value).encode()

            for chamber, member in (("house", "B000002"), ("senate", MEMBER)):
                choices[chamber] = member
                rows.append(dict(chamber=chamber, year=2027, indexed=1, highest=1, imported=1,
                                 missing=0, no_choice_rolls=[], latest_vote="2027-01-03"))
                output = root / f"update-{chamber}"
                with redirect_stdout(StringIO()):
                    build(output, published, 2027, (chamber,), fetch, if_new_rolls=True, refresh_ideas=False)
                published = Published(base, site, root, output.name)
                self.assertEqual(published.read(ARCHIVE), rows)
                self.assertEqual(len(published.read("/rolls/modern/2027.json")["rolls"]), len(choices))
                self.assertEqual(published.read("/archive/records/B000002.json"), {"2027":{"Vote":1}})
                self.assertEqual(published.read("/archive/roles/B000002.json"), {"roles":[]})
                for preset in published.read("/data/topics/presets.json")["presets"]:
                    name = preset["chamber"]
                    count = int(name in choices)
                    self.assertIn("119", preset["maps"])
                    self.assertEqual(len(published.read(preset["maps"]["120"]["sign"])["members"]), count)
                    self.assertEqual(len(published.read(f"/maps/{name}/passage/120/sign.json")["members"]), count)
                    self.assertEqual(len(published.read(f"/data/topics/{name}/120.json")["roster"]), count)
                    validation = published.read(f"/archive/spectrum/validation/{name}/all.json")
                    self.assertEqual([r["congress"] for r in validation["periods"]], [118,119,120])
                    totals = published.read(f"/data/history/{name}/passage/totals.json")
                    self.assertEqual([r["congress"] for r in totals], [7,119,120])
                    self.assertEqual(totals[-1]["rolls"], count)
                    self.assertEqual([r["congress"] for r in published.read(preset["history"])], [119,120])
            career = published.read(f"/data/history/senate/passage/members/{member_bucket(MEMBER)}.json")
            self.assertEqual(set(career[MEMBER]), {"119", "120"})

    def test_rejects_a_partial_source_archive_and_unselected_changes(self):
        before = coverage([380], [316])
        incomplete = coverage([379], [316])
        incomplete[0]["missing"] = 1
        with self.assertRaisesRegex(ValueError, "incomplete"):
            refresh_scope(before, incomplete, 2026, ("house",))
        with self.assertRaisesRegex(ValueError, "outside the requested"):
            refresh_scope(before, coverage([380, 381], [316, 317]), 2026, ("house",))
        with self.assertRaisesRegex(ValueError, "one session"):
            refresh_scope(before, before, 2028, ("house",))
        with self.assertRaisesRegex(ValueError, "incomplete"):
            refresh_scope(before, before, 2027, ("house",))
        with self.assertRaisesRegex(ValueError, "incomplete"):
            refresh_scope(before, coverage([379], [316]), 2026, ("house",))
        with self.assertRaisesRegex(ValueError, "base history"):
            merge_period([{"congress":118}], {"congress":120})

    def test_rejects_a_roster_that_drops_former_members(self):
        published = SimpleNamespace(read=lambda key: [{"bioguide": MEMBER}])
        with self.assertRaisesRegex(ValueError, "missing from the roster"):
            update_archive(published, None, None, 2027, {2027}, 120, lambda path: b"[]")

    def test_upload_only_manifest_objects_and_verify_existing_bytes(self):
        with TemporaryDirectory() as temporary:
            release = Path(temporary) / "update-one"
            key = "/rolls/modern/2026.json"
            write(release, "data" + key, {"rolls":[]})
            write(release, "manifest.json", {key:release.name, "/rolls/house/7.json":"update-older"})
            remote = {}

            def aws(args, **_):
                name = args[args.index("--key") + 1]
                if "put-object" in args:
                    self.assertEqual(args[args.index("--if-none-match") + 1], "*")
                    if name in remote:
                        return SimpleNamespace(returncode=1, stderr="PreconditionFailed")
                    body = Path(args[args.index("--body") + 1]).read_bytes()
                    remote[name] = dict(ContentLength=len(body), ContentEncoding="gzip",
                        ContentType="application/json", CacheControl=args[args.index("--cache-control") + 1],
                        Metadata=dict([args[args.index("--metadata") + 1].split("=")]))
                    return SimpleNamespace(returncode=0)
                return SimpleNamespace(stdout=json.dumps(remote[name]))

            for verify in (False, False, True):
                transfer(release, "bucket", "https://account.r2.cloudflarestorage.com",
                         verify_only=verify, run=aws)
            self.assertEqual(set(remote), {release.name + key})
            write(release, "data" + key, {"rolls":[383]})
            with self.assertRaisesRegex(ValueError, "failed verification"):
                transfer(release, "bucket", "https://account.r2.cloudflarestorage.com", run=aws)
