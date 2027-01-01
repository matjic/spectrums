"""Build and stage a Cloudflare release through the container's private binding."""
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import json
from pathlib import Path
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen

from scripts import cloudflare_site, incremental_site

GATEWAY = "http://spectrums-release.internal"
PART_SIZE = 64 * 1024 * 1024


def request(path, body=None):
    headers = {}
    if body is not None:
        headers["X-Content-SHA256"] = hashlib.sha256(body).hexdigest()
    req = Request(GATEWAY + path, data=body, headers=headers,
                  method="GET" if body is None else "PUT")
    for attempt in range(3):
        try:
            return urlopen(req, timeout=180)
        except HTTPError as error:
            if error.code < 500 or attempt == 2:
                raise
            error.close()
        except (TimeoutError, URLError):
            if attempt == 2:
                raise


def get(path):
    with request(path) as response:
        return response.read()


def put(path, body):
    with request(path, body) as response:
        if response.status != 201:
            raise RuntimeError(f"Object verification failed for {path}")


class CloudPublished(incremental_site.Published):
    def __init__(self, site, baselines, cache, pool, *, active):
        self.site = site
        self.cache = cache
        self.pool = pool
        self.present = {}
        self.overlays = json.loads(get("/previous/manifest") if active else baselines.read_bytes())

    def cache_path(self, key):
        return self.cache / hashlib.sha256(key.encode()).hexdigest()

    def download(self, key):
        release = self.overlays.get(key, "v1")
        if release is None:
            return
        destination = self.cache_path(key)
        try:
            body = get("/data/" + release + quote(key, safe="/"))
        except HTTPError as error:
            if error.code != 404 or key in self.overlays:
                raise
            error.close()
            return
        destination.write_bytes(gzip.decompress(body) if body.startswith(b"\x1f\x8b") else body)

    def prefetch(self, keys):
        pending = sorted({key for key in keys if key not in self.present
                          and (key in self.overlays or not (self.site / key[1:]).is_file())})
        for key, _ in zip(pending, self.pool.map(self.download, pending), strict=True):
            self.present[key] = self.cache_path(key).is_file()

    def read(self, key, default=None):
        site_path = self.site / key[1:]
        if key not in self.overlays and site_path.is_file():
            return json.loads(site_path.read_bytes())
        self.prefetch((key,))
        if self.present[key]:
            return json.loads(self.cache_path(key).read_bytes())
        return default

    def keys_under(self, prefix):
        keys = {key for key in self.overlays if key.startswith(prefix)}
        cursor = ""
        while True:
            page = json.loads(get("/list?" + urlencode({"prefix": prefix, "cursor": cursor})))
            keys.update(page["keys"])
            cursor = page.get("cursor")
            if not cursor:
                return keys


def download_checkpoint(path):
    manifest = json.loads(get("/previous/checkpoint/manifest.json"))
    if (manifest["format"] != "pgcustom" or manifest["postgres_major"] != 19
            or not isinstance(manifest["parts"], list) or not manifest["parts"]):
        raise ValueError("Unexpected checkpoint format")
    total = hashlib.sha256()
    with path.open("wb") as archive:
        for index, part in enumerate(manifest["parts"]):
            expected = f"part-{index:03}"
            if (part["name"] != expected or type(part["bytes"]) is not int
                    or not 0 < part["bytes"] <= PART_SIZE):
                raise ValueError("Invalid checkpoint part")
            body = get("/previous/checkpoint/" + expected)
            if len(body) != part["bytes"] or hashlib.sha256(body).hexdigest() != part["sha256"]:
                raise ValueError("Invalid checkpoint part digest")
            archive.write(body)
            total.update(body)
    if total.hexdigest() != manifest["sha256"]:
        raise ValueError("Invalid checkpoint digest")


def stage_checkpoint(path):
    parts = []
    total = hashlib.sha256()
    with path.open("rb") as archive:
        while body := archive.read(PART_SIZE):
            name = f"part-{len(parts):03}"
            parts.append({"name": name, "bytes": len(body), "sha256": hashlib.sha256(body).hexdigest()})
            put("/checkpoint/" + name, body)
            total.update(body)
    if not parts:
        raise ValueError("Empty checkpoint")
    manifest = {"format": "pgcustom", "postgres_major": 19, "sha256": total.hexdigest(), "parts": parts}
    put("/checkpoint/manifest.json", incremental_site.encoded(manifest))


def stage_release(output, pool):
    manifest = json.loads((output / "manifest.json").read_bytes())
    data = output / "data"
    files = {"/" + path.relative_to(data).as_posix(): path for path in data.rglob("*.json")}
    expected = {key for key, release in manifest.items() if release == output.name}
    if files.keys() != expected:
        raise ValueError("Manifest and release objects differ")

    def upload(item):
        key, path = item
        put("/release" + quote(key, safe="/"), gzip.compress(path.read_bytes(), compresslevel=5, mtime=0))

    for _ in pool.map(upload, sorted(files.items())):
        pass
    for name, path in {
        "manifest.json": output / "manifest.json",
        "cloudflare-data.mjs": output / "site/cloudflare-data.mjs",
        "archive.html": output / "site/archive/index.html",
    }.items():
        put("/artifact/" + name, path.read_bytes())
    direct = {key: release for key, release in manifest.items() if cloudflare_site.direct(key)}
    put("/artifact/direct.json", incremental_site.encoded(direct))
    return len(files)


def build(release, year, active, rehearsal, ideas, chambers):
    path = Path("working")
    path.mkdir()
    cache = path / "cache"
    cache.mkdir()
    output = path / release
    with ThreadPoolExecutor(max_workers=12) as pool:
        published = CloudPublished(Path("bootstrap/site"), Path("bootstrap/manifest.json"),
                                   cache, pool, active=active)
        if chambers == ("rebuild-tallies",):
            from scripts import rebuild_tallies
            rebuild_tallies.build(output, published)
        else:
            incremental_site.build(output, published, year, chambers,
                                   if_new_rolls=not rehearsal, refresh_ideas=ideas)
        if not output.exists():
            return
        print(f"staged-objects|{stage_release(output, pool)}", flush=True)


if __name__ == "__main__":
    command, *args = sys.argv[1:]
    if command == "download":
        download_checkpoint(Path(args[0]))
    elif command == "checkpoint":
        stage_checkpoint(Path(args[0]))
    elif command == "build":
        release, year, active, rehearsal, ideas, *chambers = args
        build(release, int(year), active == "1", rehearsal == "1", ideas == "1", tuple(chambers))
    else:
        raise ValueError("Unknown cloud refresh command")
