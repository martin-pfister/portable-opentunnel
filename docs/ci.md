# Build, CI, and releases

See the [CI runs](https://github.com/martin-pfister/portable-opentunnel/actions/workflows/ci.yml)
for current results, [GitHub Releases](https://github.com/martin-pfister/portable-opentunnel/releases)
for tested Linux x86-64 and ARM64 binaries, and [GHCR](https://github.com/martin-pfister/portable-opentunnel/pkgs/container/portable-opentunnel)
for multi-arch container images.

## Build from source

Use the Rust toolchain pinned in [`rust-toolchain.toml`](../rust-toolchain.toml).
Install a musl C compiler (`musl-tools` on Debian/Ubuntu) for `ring` and
Binutils for the linkage check. On x86-64 hardware, `musl-tools` provides the
x86-64 target; the ARM64 target needs ARM64 hardware or a cross musl toolchain
such as [`musl.cc`'s aarch64-linux-musl-cross](https://musl.cc/). A cross
build needs that compiler exported for both `ring`'s C sources and the final
link, which read different variables:

```bash
export CC_aarch64_unknown_linux_musl=/opt/cross/bin/aarch64-linux-musl-gcc
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=/opt/cross/bin/aarch64-linux-musl-gcc
```

```bash
# x86-64:
MUSL_TARGET=x86_64-unknown-linux-musl
. scripts/ci/musl-env.sh
cargo build --release --locked --target "$MUSL_TARGET"
scripts/ci/check-static-elf.sh "target/$MUSL_TARGET/release/portable-opentunnel"

# ARM64 (same commands with MUSL_TARGET=aarch64-unknown-linux-musl and a
# matching musl compiler installed).
```

The linkage check verifies that the binary has no dynamic loader or
`DT_NEEDED` entries.

## Local checks

```sh
scripts/ci/local-checks.sh           # format, lint, dependency gate, static build and its tests
scripts/ci/local-checks.sh --no-musl # host tests instead of the static build
```

The first runs the same [tests as CI](#how-the-tests-run). Builds and
dependency checks may need downloads. If a development sandbox denies writes
of PEM fixtures to its default temp directory, set `TMPDIR` to a writable
directory that permits those files.

## Dependency policy

Install the same dependency checker as [CI](../.github/workflows/ci.yml):

```sh
cargo install cargo-deny --locked --version 0.21.0
cargo deny --all-features --locked check
```

[`deny.toml`](../deny.toml) enforces allowed licenses, RustSec advisories and
yanks, dependency bans, and crates.io-only sources. Dependencies must be
suitable for redistribution in a static binary. To inspect licenses manually
(not a substitute for the gate):

```sh
cargo metadata --locked --format-version 1 |
  jq -r '.packages[] | "\(.name) \(.version) \(.license // "UNKNOWN")"' |
  sort -u
```

Dependabot opens weekly Cargo and Actions update PRs without auto-merging.
Follow the [SDK upgrade checklist](sdk-upgrades.md) before changing the SDK pin.

## What CI checks

[CI](../.github/workflows/ci.yml) runs on pull requests, pushes to `main`,
and manual dispatches. A push to `main` that only changes Markdown files or
`LICENSE` does not run CI, so it publishes nothing: its pull request already
passed, and the binary cannot have changed. Its jobs:

1. **Quality:** [actionlint](https://github.com/rhysd/actionlint) on the
   workflow (including shellcheck on every `run` block), shellcheck on
   `scripts/ci`, formatting, Clippy with warnings denied, and the committed
   lockfile. Linting matters most for the publishing jobs, which only run on
   `main`.
2. **Dependencies:** the `cargo-deny` gate.
3. **Tests:** build the static release binary, verify its linkage, and run
   [the tests](#how-the-tests-run) against it. A matrix runs the same job per
   supported target, each on a native runner of its architecture
   (`ubuntu-24.04-arm` for ARM64), so the tests execute the actual binary.
4. **Release:** on pushes to `main` only, once all three pass, publish the
   exact tested packages.
5. **Docker image build and smoke test:** on pull requests and manual
   dispatches, builds the [Dockerfile](../Dockerfile)'s image from source,
   checks the source-built binary's linkage, then feeds that binary through
   the tested-binary path the publishing job uses. Both images get the same
   [smoke test](#container-images) as the published ones, so neither path can
   rot while publishing only repackages tested binaries.
6. **Container images:** on pushes to `main` only, publish the tested
   packages as images ([below](#container-images)).

Every check job installs the toolchain named in `rust-toolchain.toml`, the
only place the Rust version is pinned. Actions are pinned to commit SHAs.
Build and test jobs inherit `contents: read`; the release job gets
`contents: write`, and the container jobs get `packages: write`, all with the
built-in token. The publishing jobs check out the triggering commit without
persisted credentials and verify every downloaded package with
[`verify-package.sh`](../scripts/ci/verify-package.sh), the one copy of that
check. They never compile code: they publish the test job's packages, and the
image build only copies the tested binary onto Alpine. There is no
`pull_request_target` trigger.

## How the tests run

[`test-static.sh`](../scripts/ci/test-static.sh) is the whole test step, in
CI and locally. It builds the static release binary, checks its linkage, runs
the test suite compiled for musl against that binary, and checks the CLI exit
codes and streams. It needs musl-tools and Binutils, but no container.

The integration tests start the binary with a cleared environment and private
`HOME`, `TMPDIR` and XDG directories. They talk only to loopback fixtures:
every other host is routed to a proxy that refuses connections, so a test that
forgets `--api` fails instead of registering a tunnel with the hosted service.

Two variables control the tests:

- `PORTABLE_OPENTUNNEL_TEST_BINARY` is the absolute path of the binary under
  test. When unset, tests use the debug build Cargo made for the test run.
- `PORTABLE_OPENTUNNEL_TEST_HOST` names a host mapped to `127.0.0.1` in
  `/etc/hosts`, to test a target given by a hostname other than `localhost`.
  CI sets it; when unset, that test is skipped.

`MUSL_TARGET` selects the build target (default `x86_64-unknown-linux-musl`).
The tests run target binaries directly, so cross targets need emulation.

## Automatic releases on `main`

On pushes to `main`, the test job packages the tested binary for each target:
`portable-opentunnel-linux-x86_64.tar.gz` and
`portable-opentunnel-linux-aarch64.tar.gz`, each alongside
`<archive>.sha256`. These public asset names stay the same across
releases; the build number is in the release tag.

Each leg uploads its package as the Actions artifact `package-<target>`. A
re-run of a leg replaces its artifact, and a leg that is not re-run keeps its
earlier one, so a partial re-run (for example, only a failed ARM64 leg) can
still publish both targets.

The publishing job downloads the tested packages from the matrix artifacts and
verifies, for each target, the file set, the checksum, and the internal
`portable-opentunnel-linux-<arch>.metadata.json` (build, commit, run, attempt,
target, digest) with [`verify-package.sh`](../scripts/ci/verify-package.sh).
It tags the tested commit as
`build-<number>` and publishes after uploading every archive and checksum. The
Actions artifacts, including the metadata, expire after 30 days; the release
assets do not share that retention limit.

Build numbers come from `github.run_number`, so failed and non-release runs
can leave gaps. The published binary reports its release tag in `--version`
(for example, `portable-opentunnel build-42`); local builds report `dev`.
There is no Cargo package version to maintain. Reruns can finish a draft but
do not replace a published release. An older build finishing late does not
replace a newer numbered release as Latest.

## Container images

On pushes to `main`, the docker jobs publish the tested packages as
container images to
[GHCR](https://github.com/martin-pfister/portable-opentunnel/pkgs/container/portable-opentunnel);
[docs/docker.md](docker.md) describes the tags and compose usage.

`docker-push` runs one leg per supported architecture, each on a native
runner of that architecture so no QEMU is involved. A leg runs the release
job's `verify-package.sh` on its target's package, unpacks the tested binary
into the build context, and builds a single-platform image whose only
instructions copy that binary onto Alpine. It pushes
`build-<number>-x86_64` / `build-<number>-aarch64` and runs
[`smoke-test-image.sh`](../scripts/ci/smoke-test-image.sh) on the pushed image
by digest on the native runner: `--version` must report the same build ID the
test job baked into the binary, `url` on empty state must exit 3, and a fresh
named volume must be writable by the image's default user.

`docker-manifest` runs after the release job, so every image tag has its
GitHub Release. It merges the architecture tags with
`docker buildx imagetools create` into the multi-arch `build-<number>` tag
and, if this build is the Latest release, `latest`. The release job already
keeps an older build finishing late from becoming Latest, so the `latest`
image tag never moves backwards either. The job joins its own publish queue.
The image contains exactly the tested, checksum-verified binary,
byte-for-byte the same as the release assets.

A GHCR package created with the workflow token starts private. After the
first publish, flip the package to public once in the repository's package
settings.
