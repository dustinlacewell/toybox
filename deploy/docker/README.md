# Toybox server in Docker

The image runs the signed release of `toybox-server` (Linux x86-64 or ARM64).
The build downloads it from GitHub and checks its signature, the same way
`install.sh --release` does.

## Folders

| In the container | What | Size |
|---|---|---|
| `/data` | `server.json` (tokens), `cache/` (thumbnails), `uploads/` (imports in progress) | small |
| `/data/library` | the assets and `_library_config/library.db` | the whole library |

Mount `/data/library` separately to keep the library on a big disk and the rest
on fast storage. Imports work across the two: finished uploads are copied into
the library when they cannot be linked.

The library database is SQLite. Give it a real filesystem: a local disk, not a
network share (NFS, SMB). On Unraid, mount the disk path
(`/mnt/disk1/...`) or a pool path (`/mnt/cache/...`) rather than `/mnt/user/...`.

## First start

```sh
docker compose build
docker compose run --rm toybox toybox-server init --name "My library"
docker compose up -d
```

`init` prints the admin token once. Paste it into the desktop app with the
server's address.

## Moving an existing server into Docker

Stop the old server, copy its data folder (default `/var/lib/toybox`) to the
folders you mount, keeping `library/` as the library folder, and make the
user the container runs as (`user:` in compose.yml) their owner. Tokens,
thumbnails and the library database come along; nothing needs re-importing.

```sh
sudo systemctl stop toybox-server
rsync -a /var/lib/toybox/ /srv/toybox/data/ --exclude library
rsync -a /var/lib/toybox/library/ /srv/toybox/library/
chown -R 1000:1000 /srv/toybox
```

## Day to day

```sh
docker compose exec toybox toybox-server status
docker compose exec toybox toybox-server token add --name "alice laptop" --role read
docker compose exec toybox toybox-server token list
```

**Upgrading:** change `TOYBOX_VERSION`, then `docker compose build && docker
compose up -d`. The server migrates the library on start, taking a snapshot of
the database first. Don't use `toybox-server update` inside the container; it
replaces the program, and the next image would put the old one back.
