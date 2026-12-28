#!/bin/sh
# Run from the repository root with the public release that bootstraps the workflow.
set -eu

baseline=${1:?Provide the directory containing the published manifest.json and site/}
test -f "$baseline/manifest.json"
test -f "$baseline/site/cloudflare-data.mjs"
mkdir -p target/cloud-refresh-assets
stage=$(mktemp -d target/cloud-refresh-pack.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/bootstrap"
cp "$baseline/manifest.json" "$stage/bootstrap/manifest.json"
cp -R "$baseline/site" "$stage/bootstrap/site"
COPYFILE_DISABLE=1 tar --exclude '__pycache__' -czf "$stage/release-source.tar.gz" \
    Cargo.toml Cargo.lock src migrations data scripts worker/data.mjs -C "$stage" bootstrap
mv "$stage/release-source.tar.gz" target/cloud-refresh-assets/
