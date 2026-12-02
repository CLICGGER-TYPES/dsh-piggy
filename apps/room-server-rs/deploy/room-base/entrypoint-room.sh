#!/bin/sh
# room-server container entrypoint.
# The container is intentionally dumb: config validation, data dir, and admin
# socket are the server's job. Do not chown as non-root.
set -eu

CONFIG="${DSH_PIGGY_CONFIG:-/etc/dsh-piggy/room.toml}"

if [ ! -f "$CONFIG" ]; then
  echo "room-entrypoint: config not found: $CONFIG" >&2
  exit 1
fi

if [ ! -d /run/dsh-piggy ]; then
  echo "room-entrypoint: /run/dsh-piggy is missing" >&2
  exit 1
fi

exec /usr/local/bin/dsh-piggy-room-server serve --config "$CONFIG"
