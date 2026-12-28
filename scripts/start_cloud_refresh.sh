#!/bin/sh
# Give the release process its own I/O so the container RPC can return.
nohup sh -c '
    sh scripts/cloud_refresh.sh "$@" > build.stdout 2> build.stderr
    printf "%s\n" "$?" > build.exit.tmp
    mv build.exit.tmp build.exit
' cloud-refresh "$@" </dev/null >/dev/null 2>&1 &
