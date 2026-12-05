#!/usr/bin/env bash
# Package a release executable with the metadata required by the release
# contract: fixed-name archive, SHA-256 checksum, build version, commit, target
# triple, and the actual byte size. It also re-checks static linkage so an
# artifact is never published with a hidden dynamic loader.
#
# Usage:
#   package-artifact.sh --binary PATH --target TRIPLE --outdir DIR
#
# The release targets and their published asset names:
#   x86_64-unknown-linux-musl   -> portable-opentunnel-linux-x86_64.tar.gz
#   aarch64-unknown-linux-musl  -> portable-opentunnel-linux-aarch64.tar.gz
# The build version comes from PORTABLE_OPENTUNNEL_BUILD_ID (default: dev).
# Other metadata comes from GITHUB_SHA (fallback: git rev-parse HEAD) and
# GITHUB_RUN_ID / GITHUB_RUN_ATTEMPT (empty outside CI).
set -euo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$here/../.." && pwd)

binary=
target=
outdir=
version=${PORTABLE_OPENTUNNEL_BUILD_ID:-dev}

while [[ $# -gt 0 ]]; do
  case $1 in
    --binary) binary=${2:?--binary needs a value}; shift 2 ;;
    --target) target=${2:?--target needs a value}; shift 2 ;;
    --outdir) outdir=${2:?--outdir needs a value}; shift 2 ;;
    -h|--help) awk '/^set -euo/{exit} NR>1{print}' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "package-artifact: unknown argument: $1" >&2; exit 2 ;;
  esac
done

[[ -n $binary ]] || { echo "package-artifact: --binary is required" >&2; exit 2; }
[[ -n $target ]] || { echo "package-artifact: --target is required" >&2; exit 2; }
[[ -n $outdir ]] || { echo "package-artifact: --outdir is required" >&2; exit 2; }
case $target in
  # The published asset name derives from the target triple. Keep this mapping
  # in step with the release job's stem derivation in .github/workflows/ci.yml.
  x86_64-unknown-linux-musl) arch=x86_64 ;;
  aarch64-unknown-linux-musl) arch=aarch64 ;;
  *) echo "package-artifact: unsupported release target: $target" >&2; exit 2 ;;
esac
[[ -f $binary ]] || { echo "package-artifact: missing binary: $binary" >&2; exit 1; }

commit=${GITHUB_SHA:-}
if [[ -z $commit ]] && command -v git >/dev/null 2>&1 && git -C "$repo_root" rev-parse HEAD >/dev/null 2>&1; then
  commit=$(git -C "$repo_root" rev-parse HEAD)
fi
[[ -n $commit ]] || commit=unknown

name=portable-opentunnel
archive="$name-linux-$arch"
size=$(stat -c '%s' "$binary")

mkdir -p "$outdir"
work=$(mktemp -d "${TMPDIR:-/tmp}/package-artifact.XXXXXX")
trap 'rm -rf "$work"' EXIT

cp "$binary" "$work/$name"
chmod 0755 "$work/$name"

# The published artifact must be statically linked; verify the copy that ships.
"$here/check-static-elf.sh" "$work/$name"

# Static linkage says nothing about the CPU architecture, so the ELF machine
# type must match the requested target, or an x86-64 binary could ship under
# the ARM64 asset name.
case $target in
  x86_64-unknown-linux-musl) machine='Advanced Micro Devices X86-64' ;;
  aarch64-unknown-linux-musl) machine='AArch64' ;;
esac
actual_machine=$(readelf -h "$work/$name" | sed -n 's/^[[:space:]]*Machine:[[:space:]]*//p')
if [[ $actual_machine != "$machine" ]]; then
  echo "package-artifact: $name was built for $actual_machine, not $machine ($target)" >&2
  exit 1
fi

tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='@0' -czf \
  "$outdir/$archive.tar.gz" -C "$work" "$name"

(
  cd "$outdir"
  sha256sum "$archive.tar.gz" > "$archive.tar.gz.sha256"
)

cat > "$outdir/$archive.metadata.json" <<EOF
{
  "name": "$name",
  "version": "$version",
  "target": "$target",
  "commit": "$commit",
  "run_id": "${GITHUB_RUN_ID:-}",
  "run_attempt": "${GITHUB_RUN_ATTEMPT:-}",
  "binary_bytes": $size,
  "archive": "$archive.tar.gz",
  "archive_sha256": "$(cut -d' ' -f1 "$outdir/$archive.tar.gz.sha256")",
  "linked": "static",
  "generated_by": "scripts/ci/package-artifact.sh"
}
EOF

echo "package-artifact: $outdir/$archive.tar.gz"
echo "package-artifact: $outdir/$archive.tar.gz.sha256"
echo "package-artifact: $outdir/$archive.metadata.json"
echo "package-artifact: target=$target commit=$commit binary_bytes=$size"
