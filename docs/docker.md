# Running in Docker and docker-compose

Images for x86-64 and ARM64 are published to
[GHCR](https://github.com/martin-pfister/portable-opentunnel/pkgs/container/portable-opentunnel)
on every automated build (see [ci.md](ci.md#container-images) for how). The
image is Alpine-based, about 10 MB, runs as a non-root user (`ot`), and holds
only the static binary — the same checksum-verified binary the GitHub Release
ships.

## Tags

| Tag | Meaning |
| --- | --- |
| `latest` | Newest successful build; only moves forward, like the Releases' Latest |
| `build-42` | One automated build, both architectures in one manifest |
| `build-42-x86_64`, `build-42-aarch64` | One architecture only |

Pin `build-<n>` for reproducibility; use `latest` for convenience.

## docker-compose

```yaml
services:
  app:
    image: registry.example/my-app:1.2.3

  tunnel:
    image: ghcr.io/martin-pfister/portable-opentunnel:latest
    command: up app:3000 --dir /state
    volumes:
      - tunnel-state:/state
    restart: unless-stopped

volumes:
  tunnel-state:
```

- `command` accepts any [subcommand](operations.md#commands); a bare container
  prints `--help`.
- No ports need publishing: the container only makes outbound connections.
- `docker compose stop` sends SIGTERM; `up` closes the tunnel, keeps the URL,
  and exits 143. The default stop timeout is enough, as nothing is deleted.
- `restart: unless-stopped` brings the tunnel back with the same URL after a
  reboot or a fatal tunnel error (exit status 1).
- For several services, serve them all from the one tunnel with
  [named routes](operations.md#named-routes), each at its own URL:
  `command: up web=app:3000 wiki=otherapp:8000 --dir /state`.

Use `up`, not `ephemeral`, here: `ephemeral` deletes its URL on every exit, so
each restart would produce a new one.

## The URL

`up` creates the URL on its first start and saves it, with the credentials
that control it, in the `/state` volume. Later starts reuse it, so the URL
stays the same across restarts, `docker compose down`/`up`, and image updates.
It changes only if the volume is removed.

```sh
# Print the URL of the running tunnel:
docker compose exec tunnel portable-opentunnel url --dir /state

# Print it while the tunnel is stopped (exit status 3 if there is none yet):
docker compose run --rm --no-deps tunnel url --dir /state

# Create the URL before the first start, for example to configure the app:
docker compose run --rm --no-deps tunnel init --dir /state
```

With named routes, add the names to print their URLs, one per line:
`url --dir /state web wiki`. `url` reads the volume only and works offline.
The URLs are also printed on stdout each time the tunnel connects:
`docker compose logs tunnel`.

To retire the URL, delete it at the service before removing the volume;
otherwise it stays registered with no credentials left to delete it:

```sh
docker compose stop tunnel
docker compose run --rm --no-deps tunnel delete --dir /state
docker compose down -v
```

## Targeting services

The tunnel connects to its targets from inside the tunnel container, so
`127.0.0.1` is the container itself, not your host or another service.

- **Another compose service:** target it by service name, such as `app:3000`.
  The static binary resolves names through Docker's embedded DNS.
- **A service on the same host, outside compose:** use `host.docker.internal`
  together with `extra_hosts: ["host.docker.internal:host-gateway"]`, or run
  with `network_mode: host` and use a loopback address.
- Hostnames from `/etc/hosts` work as elsewhere; see
  [static binary limitations](operations.md#static-binary-limitations).

## State directory

`--dir` must point at a persisted location. Otherwise every new container
creates a new URL, and the credentials of the old one are lost with its
container, so it [can no longer be deleted](operations.md#recovery).

- **Named volumes** (as above) work without configuration: `/state` is owned
  by the image's default user, and Docker initializes a fresh named volume
  with that ownership.
- **Bind mounts** are owned by the host user, so run the container with that
  identity by adding `user: "1000:1000"` to the service (the image user's own
  uid is irrelevant then).
- Concurrency rules are unchanged: one process per state directory, and a
  filesystem shared by several nodes must support `flock`.

## Non-root user

The image runs as `ot`, a system user created at build time. The binary needs
no privileges: it only connects out and writes its state directory.
`ephemeral` writes under `$TMPDIR` (set to `/tmp` in the image), which is
world-writable.

## Certificates and proxies

Same as outside containers: mount a PEM file and pass `--ca-cert` (or set
`OPENTUNNEL_CA_CERT`), set `SSL_CERT_FILE` for an alternative system store, or
set the usual proxy variables. See
[TLS, proxies, and private services](operations.md#tls-proxies-and-private-services).

## Debugging

The image is Alpine, so a shell is available by overriding the entrypoint:

```sh
docker run --rm -it --entrypoint sh \
  ghcr.io/martin-pfister/portable-opentunnel:latest
```

`--version` reports the build the image was made from, for example
`portable-opentunnel build-42`; the same value is in the
`org.opencontainers.image.version` label, and the source revision is in
`org.opencontainers.image.revision`.
