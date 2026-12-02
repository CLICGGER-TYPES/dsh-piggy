# room-base

One-command deployment files for `dsh-piggy-room-server` (Docker Compose by
default, systemd with `--binary`) plus the optional loopback-only roulette
authority and a Caddy HTTPS overlay.

Full guide: [`../README.md`](../README.md).

Quick start from the repository root:

```bash
# Domain + automatic HTTPS
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --domain piggy.example.com --yes

# Public IP + HTTP (temporary/testing only; explicit opt-in)
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --ip 203.0.113.8 --port 47824 --insecure-http --yes

# Bare metal + systemd
sudo bash apps/room-server-rs/deploy/room-base/install.sh \
  --binary --domain piggy.example.com --yes
```

The installer copies the managed files to `/opt/dsh-piggy`, generates
`config/room.toml`, `.env`, `secrets/authority.secret` and a room code, checks
Docker/ports/DNS, and prints the invite string plus admin commands. It never
changes the firewall, DNS, or runs `sudo` itself.

Security shape:

- room publishes only 80/443 in HTTPS mode; 47824 is loopback inside room's
  network namespace.
- authority shares room's netns and listens on `127.0.0.1:47825`; it is never
  published.
- admin uses `/run/dsh-piggy/admin.sock` only; no TCP/Web/RCON.
- public HTTP requires explicit `--insecure-http`.

Tests and known gaps are recorded in the internal workspace task
`20261202-room-base-deploy` and in the parent README.
