#!/usr/bin/env bash
# Verify one downloaded package artifact before anything publishes it, and
# print its target triple on stdout. The release job and the docker-push job
# both run this, so the GitHub Release and the container images accept exactly
# the same packages.
#
# Usage: verify-package.sh <artifact-dir>
#
# <artifact-dir> is a directory as actions/download-artifact extracts it
# without merge-multiple, named after the artifact: package-<target>.
#
# Checks:
#   - the name carries a supported target
#   - the directory holds exactly the archive, its checksum, and the metadata
#     that package-artifact.sh writes for that target
#   - the archive matches its checksum
#   - the metadata names this build, commit, and run, an attempt of this run
#     up to the current one (a leg that was not re-run keeps its earlier
#     package), the target, the archive and its digest, and static linkage
#
# Reads from the environment (all set in CI):
#   PORTABLE_OPENTUNNEL_BUILD_ID  the build ID, such as build-42
#   RELEASE_TARGETS               space-separated supported target triples
#   GITHUB_SHA, GITHUB_RUN_ID     the accepted commit and this run
#   GITHUB_RUN_ATTEMPT            this run's current attempt
set -euo pipefail

dir=${1:?usage: verify-package.sh <artifact-dir>}
dir=${dir%/}
tag=${PORTABLE_OPENTUNNEL_BUILD_ID:?PORTABLE_OPENTUNNEL_BUILD_ID is required}
: "${RELEASE_TARGETS:?RELEASE_TARGETS is required}"
: "${GITHUB_SHA:?GITHUB_SHA is required}"
: "${GITHUB_RUN_ID:?GITHUB_RUN_ID is required}"
: "${GITHUB_RUN_ATTEMPT:?GITHUB_RUN_ATTEMPT is required}"

fail() {
  echo "verify-package: $*" >&2
  exit 1
}

[[ -d $dir ]] || fail "not a directory: $dir"
name=$(basename -- "$dir")

target=${name#package-}
if [[ $target == "$name" ]]; then
  fail "unexpected artifact directory: $name"
fi
case " $RELEASE_TARGETS " in
  *" $target "*) ;;
  *) fail "unsupported target in $name: $target" ;;
esac

# The asset names derive from the target, in step with package-artifact.sh.
stem="portable-opentunnel-linux-${target%%-*}"
archive="$stem.tar.gz"
checksum="$archive.sha256"
metadata="$stem.metadata.json"

shopt -s nullglob dotglob
files=("$dir"/*)
shopt -u nullglob dotglob
expected_files=$(printf '%s\n' "$archive" "$checksum" "$metadata" | LC_ALL=C sort)
actual_files=$(printf '%s\n' "${files[@]#"$dir"/}" | LC_ALL=C sort)
if [[ $expected_files != "$actual_files" ]]; then
  {
    echo "verify-package: $name does not hold exactly the package files; expected:"
    printf '  %s\n' "$archive" "$checksum" "$metadata"
    echo "verify-package: found:"
    printf '  %s\n' "${files[@]#"$dir"/}"
  } >&2
  exit 1
fi

echo "verify-package: verifying $name" >&2
# Compare the digest, not sha256sum's full output: the stored checksum names
# the archive as package-artifact.sh wrote it, while the recomputed line
# carries this directory's path.
digest=$(sha256sum "$dir/$archive" | cut -d' ' -f1)
if [[ $(cut -d' ' -f1 "$dir/$checksum") != "$digest" ]]; then
  fail "$name/$checksum does not match $archive"
fi

# -s with length == 1 rejects a metadata file holding more than one document.
if ! jq -se --arg tag "$tag" --arg sha "$GITHUB_SHA" --arg run "$GITHUB_RUN_ID" \
  --argjson current "$GITHUB_RUN_ATTEMPT" --arg target "$target" \
  --arg archive "$archive" --arg digest "$digest" \
  'length == 1
   and (.[0] | .version == $tag and .commit == $sha and .run_id == $run
        and (.run_attempt | test("^[1-9][0-9]*$"))
        and (.run_attempt | tonumber) <= $current and .target == $target
        and .archive == $archive and .archive_sha256 == $digest
        and .linked == "static")' \
  "$dir/$metadata" >/dev/null; then
  fail "$name/$metadata does not describe this build's $target package"
fi

printf '%s\n' "$target"
