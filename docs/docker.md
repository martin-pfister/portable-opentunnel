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
    command: up web=app:3000 --dir /state
    volumes:
      - tunnel-state:/state
    stop_grace_period: 30s

volumes:
  tunnel-state:
```

- The URLs are printed on stdout: `docker compose logs -f tunnel`.
- `command` accepts any [subcommand](operations.md#commands); a bare container
  prints `--help`.
- No ports need publishing: the container only makes outbound connections.
- `stop_grace_period` should exceed `--shutdown-timeout` (default 15 seconds)
  so the URL's deletion finishes before Docker kills the container.
- `docker compose stop` sends SIGTERM; the binary cleans up and exits 143.

## Targeting services

The tunnel connects to its targets from inside the tunnel container, so
`127.0.0.1` is the container itself, not your host or another service.

- **Another compose service:** target it by service name, such as `app:3000`
  or the named route `web=app:3000`. The static binary resolves names through
  Docker's embedded DNS.
- **A service on the same host, outside compose:** use `host.docker.internal`
  together with `extra_hosts: ["host.docker.internal:host-gateway"]`, or run
  with `network_mode: host` and use a loopback address.
- Hostnames from `/etc/hosts` work as elsewhere; see
  [static binary limitations](operations.md#static-binary-limitations).

## State directory

`--dir` must point at a persisted location, or the URL's credentials are lost
with the container and the URL can only be deleted by [retrying the printed
command](operations.md#recovery).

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
