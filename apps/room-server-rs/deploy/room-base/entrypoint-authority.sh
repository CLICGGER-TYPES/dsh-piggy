#!/bin/sh
# room-authority container entrypoint.
# Read the shared secret from a file so it does not appear in `docker inspect`
# environment metadata or in the process command line.
set -eu

SECRET_FILE="${ROOM_AUTHORITY_SECRET_FILE:-/run/secrets/authority_secret}"

if [ ! -r "$SECRET_FILE" ]; then
  echo "authority-entrypoint: cannot read $SECRET_FILE" >&2
  exit 1
fi

ROOM_AUTHORITY_SECRET="$(cat "$SECRET_FILE")"
if [ -z "$ROOM_AUTHORITY_SECRET" ]; then
  echo "authority-entrypoint: authority secret is empty" >&2
  exit 1
fi
export ROOM_AUTHORITY_SECRET

# 127.0.0.1 is required by room-server's authority URL validation. Compose uses
# network_mode: service:room so this is the room container's loopback.
exec node /opt/dsh-piggy/apps/room-authority/authority.mjs --listen 127.0.0.1 --port 47825
