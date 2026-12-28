#!/bin/sh
# This smoke test runs in a disposable Cloudflare Container.
set -eu

export DEBIAN_FRONTEND=noninteractive
apt-get -qq -o Acquire::Retries=2 update
if [ "$#" -gt 0 ]; then
    apt-get -qq -o Acquire::Retries=2 install --no-install-recommends ca-certificates curl
    curl -fsS --retry 2 --max-time 60 https://www.postgresql.org/media/keys/ACCC4CF8.asc \
        -o /usr/share/keyrings/postgresql.asc
    printf '%s\n' 'deb [signed-by=/usr/share/keyrings/postgresql.asc] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main' \
        > /etc/apt/sources.list.d/postgresql.list
    apt-get -qq -o Acquire::Retries=2 update
    apt-get -qq -o Acquire::Retries=2 install --no-install-recommends postgresql-19
    pg_bin=/usr/lib/postgresql/19/bin
else
    apt-get -qq -o Acquire::Retries=2 install --no-install-recommends \
        ca-certificates curl gcc libc6-dev postgresql > /tmp/install.log 2>&1 || {
        tail -25 /tmp/install.log >&2
        exit 1
    }
    pg_bin=/usr/lib/postgresql/17/bin

    case "$(uname -m)" in
        x86_64|aarch64) rust_target="$(uname -m)-unknown-linux-gnu" ;;
        *) echo 'Unsupported Container architecture' >&2; exit 1 ;;
    esac

    export RUSTUP_HOME=/tmp/spectrums-rustup
    export CARGO_HOME=/tmp/spectrums-cargo
    export PATH="$CARGO_HOME/bin:$PATH"
    curl -fsS --retry 2 --max-time 60 \
        "https://static.rust-lang.org/rustup/dist/$rust_target/rustup-init" -o /tmp/rustup-init
    chmod 700 /tmp/rustup-init
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.98.1
    cargo build --locked
fi

pg_data=/tmp/spectrums-pgdata
pg_socket=/tmp/spectrums-pg
install -d -m 700 -o postgres -g postgres "$pg_data" "$pg_socket"
runuser -u postgres -- "$pg_bin/initdb" -D "$pg_data" -A trust --no-locale
runuser -u postgres -- "$pg_bin/pg_ctl" -D "$pg_data" -l "$pg_data/server.log" \
    -o "-k $pg_socket -h ''" -w start
trap 'runuser -u postgres -- "$pg_bin/pg_ctl" -D "$pg_data" -m fast -w stop' EXIT
export DATABASE_URL='postgresql://postgres@localhost/postgres?host=%2Ftmp%2Fspectrums-pg'
if [ "$#" -gt 0 ]; then
    if ! "$pg_bin/pg_restore" --exit-on-error --no-owner --no-acl --jobs=4 --dbname="$DATABASE_URL" "$1" \
        > /tmp/restore.log 2>&1; then
        echo 'PostgreSQL checkpoint restore failed' >&2
        exit 1
    fi
    restored=$("$pg_bin/psql" "$DATABASE_URL" -v ON_ERROR_STOP=1 -Atc 'select count(*) from rolls')
    test "$restored" -ge 25000
    printf 'restored-rolls|%s\n' "$restored"
else
    binary=target/debug/spectrums
    "$binary" migrate
    "$binary" ingest members
    "$binary" ingest house 2026 383
    "$binary" ingest senate 2026 340
fi

runuser -u postgres -- "$pg_bin/psql" -h "$pg_socket" -U postgres -d postgres -v ON_ERROR_STOP=1 -At \
    -c "select chamber, number, count(*), count(bioguide) from casts where congress = 119 and session = 2
        and ((chamber = 'house' and number = 383) or (chamber = 'senate' and number = 340))
        group by chamber, number order by chamber" \
    > /tmp/spectrums-cast-counts
printf 'house|383|432|432\nsenate|340|100|100\n' | diff - /tmp/spectrums-cast-counts
cat /tmp/spectrums-cast-counts
