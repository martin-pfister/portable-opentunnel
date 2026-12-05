# portable-opentunnel

[![CI](https://github.com/martin-pfister/portable-opentunnel/actions/workflows/ci.yml/badge.svg)](https://github.com/martin-pfister/portable-opentunnel/actions/workflows/ci.yml)

Expose local services at public HTTPS URLs through [OpenTunnel](https://opentunnel.xyz).
The client runs in the foreground without root, systemd, or an installed
OpenTunnel CLI. It is designed for environments such as cluster batch jobs.

## Get the binary

Get the static Linux binary for your architecture from the
[latest release](https://github.com/martin-pfister/portable-opentunnel/releases/latest)
or [build from source](docs/ci.md#build-from-source). Supported: x86-64
(`x86_64`) and ARM64 (`aarch64`, for example a Raspberry Pi 3 or newer with a
64-bit OS).

```sh
url=https://github.com/martin-pfister/portable-opentunnel/releases/latest/download
archive=portable-opentunnel-linux-$(uname -m).tar.gz   # x86_64 or aarch64
curl -fLO "$url/$archive" && curl -fLO "$url/$archive.sha256" &&
  sha256sum -c "$archive.sha256" && tar -xzf "$archive"
```

## Run it with Docker

Multi-arch container images (x86-64 and ARM64) are published to GHCR on every
automated build:

```sh
docker pull ghcr.io/martin-pfister/portable-opentunnel:latest
```

In a compose setup, run the tunnel as a second service and target your
application by its service name:

```yaml
services:
  app:
    image: registry.example/my-app:1.2.3

  tunnel:
    image: ghcr.io/martin-pfister/portable-opentunnel:latest
    command: up app:3000 --dir /state
    volumes:
      - tunnel-state:/state   # holds the URL; keep it to keep the URL
    restart: unless-stopped

volumes:
  tunnel-state:
```

`up` saves the URL in the volume and never deletes it, so the URL stays the
same across restarts, `docker compose down`/`up`, and image updates. To print
it:

```sh
docker compose exec tunnel portable-opentunnel url --dir /state
```

It also appears in `docker compose logs tunnel` each time the tunnel connects.
No ports need publishing; the container only makes outbound connections. See
[Docker](docs/docker.md) for getting the URL before the first start, deleting
it, tags, and reaching services outside compose.

## Quick start: temporary URL

Start your application first. For a service listening on `127.0.0.1:3000`:

```console
$ ./portable-opentunnel ephemeral 3000
https://k3f9x2m1q7zt.abcd1234.opentunnel.xyz
```

A bare port uses `127.0.0.1`; `host:port` and `[IPv6]:port` also work. The URL
appears on stdout once the tunnel attaches. This confirms the tunnel is
connected, not that your application is healthy. Diagnostics go to stderr.

**The URL is public.** Only expose services intended to be reachable from the
internet, and configure application authentication if needed.

`ephemeral` keeps the URL's credentials in a new private directory under
`$TMPDIR` (or `/tmp`). Press Ctrl+C to stop forwarding and delete the URL.

## Reuse the same URL

Use `up` with `--dir DIR`. It forwards in the foreground and saves the URL and
its credentials in that directory. Run `up` again with the same directory to get the
same URL, even if the local port changes.

```sh
./portable-opentunnel up 3000 --dir ./my-tunnel
```

Give concurrent jobs separate directories.

`init`, `url`, and `delete` also require `--dir`:

```sh
./portable-opentunnel init   --dir ./my-tunnel  # create the URL without forwarding
./portable-opentunnel url    --dir ./my-tunnel  # print the saved URL offline
./portable-opentunnel delete --dir ./my-tunnel  # delete the URL and its local state
```

If cleanup fails, the credentials are kept and stderr shows the `delete`
command to retry with. See [recovery](docs/operations.md#recovery) for details.

## Several services from one tunnel

Name each route with `NAME=TARGET`. Every name gets its own URL under the same
tunnel, printed one per line in argument order:

```console
$ ./portable-opentunnel up web=3000 wiki=127.0.0.1:4000 --dir ./my-tunnel
https://web.abcd1234.opentunnel.xyz
https://wiki.abcd1234.opentunnel.xyz
```

To know the URLs before starting, create the tunnel first:

```sh
./portable-opentunnel init --dir ./my-tunnel          # prints the random URL; not needed here
./portable-opentunnel url  --dir ./my-tunnel web wiki # prints the named URLs offline
```

**Named URLs can be guessed**, because the tunnel's hostname appears in public
certificate logs. Use them for services with their own authentication, or add
a random part to each name. See [named routes](docs/operations.md#named-routes).

## More information

- `./portable-opentunnel --help` for flags and exit codes.
- [Operations guide](docs/operations.md): timeouts, exit status, recovery, TLS,
  proxies, and static binary limitations.
- [Docker guide](docs/docker.md): images, compose setups, the URL's lifetime,
  and the state directory in containers.
- [Slurm example](docs/slurm.md): batch script and signal handling.
- [Build and CI](docs/ci.md): source build, checks, and artifact validation.
- [SDK upgrade checklist](docs/sdk-upgrades.md) for maintainers.

MIT licensed. See [LICENSE](LICENSE).
