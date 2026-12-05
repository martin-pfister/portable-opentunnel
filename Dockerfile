# Container image for portable-opentunnel: the static binary on Alpine, run
# as a non-root user, with the tunnel state under /state.
#
# Two ways to supply the binary:
#
#   - source (default): compiles the release build with the exact toolchain
#     pinned in rust-toolchain.toml. Used for local builds.
#   - tested: takes the binary from the build context root. CI's docker-push
#     job unpacks the checksum-verified tested package there, so the
#     published image contains exactly the binary the test job tested — the
#     same contract the release job applies to the GitHub Release assets.
#
# CI's pull request check builds and smoke-tests the image both ways, feeding
# the source-built binary to the tested path, and checks the binary's linkage.
#
# The selection is BINARY_SOURCE, a global-scope ARG that names the stage to
# build from, because COPY --from does not expand variables.
#
#   docker build .                                              # from source
#   docker build --build-arg BINARY_SOURCE=tested .             # tested binary
#   docker build --target source-binary --output type=local,dest=. .
#
# BUILD_ID stamps --version (default dev); COMMIT lands in an OCI label.

ARG BINARY_SOURCE=source

FROM rust:1-alpine AS source
# ring contains C and assembly, so a musl-targeting C compiler is needed.
# Alpine is a musl host, so the native gcc builds for the pinned targets.
RUN apk add --no-cache gcc musl-dev
WORKDIR /src
# Manifests first, so toolchain and dependency layers survive source edits.
COPY rust-toolchain.toml Cargo.toml Cargo.lock README.md ./
# Install the exact toolchain the repository pins; the image's own toolchain
# is only the rustup bootstrap.
RUN rustup toolchain install
# Warm the dependency build in a cached layer: a dummy main compiles every
# dependency, then the real sources replace it and only the crate recompiles.
RUN mkdir -p src \
    && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked
COPY src ./src
ARG BUILD_ID=dev
# Drop the dummy crate's artifacts first. Cargo decides by mtime, and copied
# sources can look older than the dummy build, which would then ship as is.
RUN cargo clean --release --package portable-opentunnel
RUN PORTABLE_OPENTUNNEL_BUILD_ID="$BUILD_ID" cargo build --release --locked \
    && mkdir /out \
    && cp target/release/portable-opentunnel /out/portable-opentunnel

# Takes a binary from the build context root; see the header comment.
FROM scratch AS tested
COPY portable-opentunnel /out/portable-opentunnel

# Binary-only export target for the linkage check outside the build.
FROM scratch AS source-binary
COPY --from=source /out/portable-opentunnel /portable-opentunnel

# Alias the selected binary source under one fixed stage name for the runtime
# stage below; with the default this reuses the source stage as-is.
FROM ${BINARY_SOURCE} AS selected

# A literal tag, not an ARG, so Dependabot can propose Alpine updates.
FROM alpine:3.25 AS runtime
ARG BUILD_ID=dev
ARG COMMIT=unknown
LABEL org.opencontainers.image.title="portable-opentunnel" \
      org.opencontainers.image.description="Expose local services through OpenTunnel from a foreground process" \
      org.opencontainers.image.url="https://github.com/martin-pfister/portable-opentunnel" \
      org.opencontainers.image.source="https://github.com/martin-pfister/portable-opentunnel" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${BUILD_ID}" \
      org.opencontainers.image.revision="${COMMIT}"
# The default user owns /state so a fresh named volume mounts as a writable,
# private state directory without a manual chown. Bind mounts need a user
# override in compose; see docs/docker.md.
RUN addgroup -S ot \
    && adduser -S -D -G ot ot \
    && install -d -m 0700 -o ot -g ot /state
COPY --from=selected /out/portable-opentunnel /usr/local/bin/portable-opentunnel
ENV TMPDIR=/tmp
USER ot
ENTRYPOINT ["/usr/local/bin/portable-opentunnel"]
# No default invocation: every real use names a subcommand and targets.
CMD ["--help"]
