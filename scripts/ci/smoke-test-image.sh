#!/usr/bin/env bash
# Smoke-test a container image on the local Docker daemon. The pull request
# check runs it on images built from source and from the tested-binary path;
# the docker-push job runs it on each pushed architecture image by digest.
#
# Usage: smoke-test-image.sh <image-ref> <expected-build-id>
#
# Checks that the image:
#   - runs and reports `portable-opentunnel <expected-build-id>` in --version
#   - exits 3 for `url` on a fresh, empty named volume (documented status)
#   - can write that fresh named volume as its default user, the way
#     docker compose creates one, so `up --dir /state` works unconfigured
#
# Nothing here contacts the OpenTunnel service.
set -euo pipefail

ref=${1:?usage: smoke-test-image.sh <image-ref> <expected-build-id>}
build_id=${2:?usage: smoke-test-image.sh <image-ref> <expected-build-id>}

version=$(docker run --rm "$ref" --version)
if [[ $version != "portable-opentunnel $build_id" ]]; then
  echo "smoke-test-image: unexpected version: $version (expected portable-opentunnel $build_id)" >&2
  exit 1
fi
echo "smoke-test-image: ok: --version is $version"

volume="portable-opentunnel-smoke-$$-$RANDOM"
cleanup() { docker volume rm "$volume" >/dev/null 2>&1 || true; }
trap cleanup EXIT
docker volume create "$volume" >/dev/null

# Run `url` first, while the volume is still empty.
set +e
docker run --rm -v "$volume:/state" "$ref" url --dir /state >/dev/null 2>&1
url_status=$?
set -e
if [[ $url_status -ne 3 ]]; then
  echo "smoke-test-image: url on empty state exited $url_status (expected 3)" >&2
  exit 1
fi
echo "smoke-test-image: ok: url on empty state exits 3"

docker run --rm -v "$volume:/state" --entrypoint sh "$ref" \
  -c 'touch /state/writable && test -f /state/writable'
echo "smoke-test-image: ok: a fresh named volume is writable by the image user"
