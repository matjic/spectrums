#!/bin/sh
# Runs in an ephemeral Cloudflare release container.
set -eu

release=$1
year=$2
active=$3
rehearsal=$4
shift 4

export DEBIAN_FRONTEND=noninteractive
apt-get -qq -o Acquire::Retries=2 update
apt-get -qq -o Acquire::Retries=2 install --no-install-recommends ca-certificates curl gcc libc6-dev python3
curl -fsS --retry 2 --max-time 60 https://www.postgresql.org/media/keys/ACCC4CF8.asc \
    -o /usr/share/keyrings/postgresql.asc
printf '%s\n' 'deb [signed-by=/usr/share/keyrings/postgresql.asc] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main' \
    > /etc/apt/sources.list.d/postgresql.list
apt-get -qq -o Acquire::Retries=2 update
apt-get -qq -o Acquire::Retries=2 install --no-install-recommends postgresql-19

printf 'progress|Reading the previous checkpoint\n'
checkpoint=/tmp/previous.pgcustom
python3 -m scripts.cloud_refresh download "$checkpoint"

export RUSTUP_HOME=/tmp/spectrums-rustup
export CARGO_HOME=/tmp/spectrums-cargo
export PATH="$CARGO_HOME/bin:$PATH"
rust_target="$(uname -m)-unknown-linux-gnu"
curl -fsS --retry 2 --max-time 60 \
    "https://static.rust-lang.org/rustup/dist/$rust_target/rustup-init" -o /tmp/rustup-init
chmod 700 /tmp/rustup-init
/tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.98.1
printf 'progress|Compiling the exporter\n'
cargo build --release --locked

pg_bin=/usr/lib/postgresql/19/bin
pg_data=/tmp/spectrums-pgdata
pg_socket=/tmp/spectrums-pg
install -d -m 700 -o postgres -g postgres "$pg_data" "$pg_socket"
runuser -u postgres -- "$pg_bin/initdb" -D "$pg_data" -A trust --no-locale
runuser -u postgres -- "$pg_bin/pg_ctl" -D "$pg_data" -l "$pg_data/server.log" \
    -o "-k $pg_socket -h ''" -w start
cleanup() {
    if [ -n "${exporter_pid:-}" ]; then
        kill "$exporter_pid" 2>/dev/null || :
        wait "$exporter_pid" 2>/dev/null || :
    fi
    runuser -u postgres -- "$pg_bin/pg_ctl" -D "$pg_data" -m fast -w stop
}
trap cleanup EXIT
export DATABASE_URL='postgresql://postgres@localhost/postgres?host=%2Ftmp%2Fspectrums-pg'
printf 'progress|Restoring the previous checkpoint\n'
if ! "$pg_bin/pg_restore" --exit-on-error --no-owner --no-acl --jobs=4 --dbname="$DATABASE_URL" "$checkpoint" \
    > /tmp/restore.log 2>&1; then
    echo 'PostgreSQL checkpoint restore failed' >&2
    exit 1
fi

binary=target/release/spectrums
"$binary" migrate
if [ "$*" = "rebuild-tallies" ]; then
    refresh_ideas=0
else
    printf 'progress|Syncing official roll calls and bill metadata\n'
    "$binary" ingest members
    for chamber in "$@"; do
        "$binary" sync-votes "$chamber" "$year" "$year"
    done
    if [ "$year" -ge 2027 ]; then
        unresolved=$("$pg_bin/psql" "$DATABASE_URL" -XAt -v ON_ERROR_STOP=1 -f scripts/check_roster.sql)
        if [ "$unresolved" != 0 ]; then
            echo "Roster incomplete for the 120th Congress ($unresolved casts without a matching term). Keeping the previous release." >&2
            exit 1
        fi
    fi
    bill_sync=$("$binary" sync-bills "$year")
    printf '%s\n' "$bill_sync"
    refresh_ideas=1
    if [ "$(printf '%s\n' "$bill_sync" | tail -1)" = 'linked-rolls|0' ]; then
        refresh_ideas=0
    fi
fi
SPECTRUM_EXPORT=1 "$binary" serve-db > /tmp/spectrums-export.log 2>&1 &
exporter_pid=$!
for attempt in $(seq 1 30); do
    if curl -fsS --max-time 3 http://127.0.0.1:3000/features.json >/dev/null 2>&1; then
        break
    fi
    if [ "$attempt" = 30 ] || ! kill -0 "$exporter_pid" 2>/dev/null; then
        tail -20 /tmp/spectrums-export.log >&2
        exit 1
    fi
    sleep 1
done

printf 'progress|Building and staging the affected release files\n'
python3 -m scripts.cloud_refresh build "$release" "$year" "$active" "$rehearsal" "$refresh_ideas" "$@"
if [ -e "working/$release/manifest.json" ]; then
    printf 'progress|Saving the next private checkpoint\n'
    "$pg_bin/pg_dump" --format=custom --compress=3 --no-owner --no-acl \
        --file=/tmp/next.pgcustom "$DATABASE_URL"
    "$pg_bin/pg_restore" --list /tmp/next.pgcustom >/dev/null
    python3 -m scripts.cloud_refresh checkpoint /tmp/next.pgcustom
fi
