"""Upload and verify a built incremental release using an R2 S3 credential."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import hashlib
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

from scripts.incremental_site import RELEASE

CACHE_CONTROL = "public, max-age=31536000, immutable"


def transfer(root, bucket, endpoint, *, verify_only=False, jobs=8, run=subprocess.run):
    release = root.name
    if not RELEASE.fullmatch(release):
        raise ValueError("Invalid incremental release ID")
    if not re.fullmatch(r"https://[a-z0-9]+\.r2\.cloudflarestorage\.com", endpoint):
        raise ValueError("Expected the R2 S3 endpoint")
    data = root / "data"
    objects = {"/" + path.relative_to(data).as_posix(): path for path in data.rglob("*.json")}
    manifest = json.loads((root / "manifest.json").read_bytes())
    if objects.keys() != {key for key, version in manifest.items() if version == release}:
        raise ValueError("Manifest and incremental object files differ")
    if not objects:
        print("No new R2 objects")
        return

    def upload(item):
        key, source = item
        body = gzip.compress(source.read_bytes(), compresslevel=5, mtime=0)
        digest = hashlib.sha256(body).hexdigest()
        common = ["aws", "--endpoint-url", endpoint, "--region", "auto", "--no-cli-pager", "s3api"]
        target = ["--bucket", bucket, "--key", release + key]
        if not verify_only:
            with TemporaryDirectory() as temporary:
                compressed = Path(temporary) / "data.json.gz"
                compressed.write_bytes(body)
                result = run(common + ["put-object", *target, "--if-none-match", "*",
                    "--body", str(compressed), "--content-type", "application/json",
                    "--content-encoding", "gzip", "--cache-control", CACHE_CONTROL,
                    "--metadata", "sha256=" + digest], capture_output=True, text=True)
                if result.returncode and "PreconditionFailed" not in result.stderr:
                    raise RuntimeError(f"R2 upload failed for {key}: {result.stderr.strip()}")
        result = run(common + ["head-object", *target],
                     capture_output=True, text=True, check=True)
        details = json.loads(result.stdout)
        if (details["ContentLength"] != len(body)
                or details.get("Metadata", {}).get("sha256") != digest
                or details.get("ContentType") != "application/json"
                or details.get("ContentEncoding") != "gzip"
                or details.get("CacheControl") != CACHE_CONTROL):
            raise ValueError(f"R2 object failed verification: {release + key}")

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        for _ in pool.map(upload, sorted(objects.items())):
            pass
    print(f"Verified {len(objects):,} immutable R2 objects for {release}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path)
    parser.add_argument("--bucket", default="spectrums-data")
    parser.add_argument("--endpoint", required=True)
    parser.add_argument("--verify-only", action="store_true")
    parser.add_argument("--jobs", type=int, default=8)
    args = parser.parse_args()
    transfer(args.release, args.bucket, args.endpoint, verify_only=args.verify_only, jobs=args.jobs)
