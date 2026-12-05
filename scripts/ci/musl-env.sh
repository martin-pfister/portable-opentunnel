#!/usr/bin/env bash
# Select a musl-targeting toolchain for the target named by MUSL_TARGET
# (default: x86_64-unknown-linux-musl). On each runner or host, the installed
# musl-gcc must match that target: musl-tools provides the native one, and a
# cross build needs a cross musl toolchain.
#
# Source this file; it exports variables for the current shell:
#
#   . scripts/ci/musl-env.sh
#
# Why this exists:
#   rustc uses `cc` as the linker driver for the musl target. On a glibc host,
#   plain `cc` is the GNU toolchain, and the `cc` crate would also pick it for
#   ring's C and assembly sources. Installing `musl-tools` provides `musl-gcc`,
#   which is the driver that matches the target's libc. Setting it explicitly
#   removes the guesswork and makes local runs match CI.
#
# Nothing here is required if your environment already works: the variables are
# only set when the tool is present, and are otherwise left alone with a warning
# so the failure is visible rather than silent.

MUSL_TARGET=${MUSL_TARGET:-x86_64-unknown-linux-musl}
MUSL_TARGET_ENV=$(printf '%s' "$MUSL_TARGET" | tr 'a-z-' 'A-Z_')
linker_var="CARGO_TARGET_${MUSL_TARGET_ENV}_LINKER"
# Cargo reads its linker variable in the upper-cased spelling. The `cc` crate,
# which compiles ring's C sources, is different: it reads CC_<target> with the
# target's dashes replaced by underscores and the original case kept, before
# falling back to TARGET_CC and CC.
cc_var="CC_${MUSL_TARGET//-/_}"

# Persist a variable for later CI steps when running under GitHub Actions, where
# each step is a separate shell. Locally this is a no-op.
persist() {
  if [[ -n ${GITHUB_ENV:-} ]]; then
    printf '%s=%s\n' "$1" "$2" >> "$GITHUB_ENV"
  fi
}

if command -v musl-gcc >/dev/null 2>&1; then
  MUSL_CC=$(command -v musl-gcc)
  # The installed musl-gcc builds for the architecture it was installed on. If
  # it does not match the requested target (cross-building from another host),
  # leave the variables unset so cargo fails visibly instead of quietly
  # linking x86-64 objects into an arm binary.
  cc_arch=$("$MUSL_CC" -dumpmachine 2>/dev/null | cut -d- -f1)
  if [[ $cc_arch == "${MUSL_TARGET%%-*}" ]]; then
    export "$linker_var=$MUSL_CC"
    export "$cc_var=$MUSL_CC"
    persist "$linker_var" "$MUSL_CC"
    persist "$cc_var" "$MUSL_CC"
    echo "musl-env: using $MUSL_CC for $MUSL_TARGET"
  else
    echo "musl-env: warning: $MUSL_CC targets $cc_arch, not $MUSL_TARGET." >&2
    echo "musl-env: leaving any existing $linker_var and $cc_var settings" >&2
    echo "musl-env: unchanged. For a cross build, install a matching musl" >&2
    echo "musl-env: toolchain and point both variables at its compiler." >&2
  fi
else
  echo "musl-env: warning: musl-gcc not found; relying on the default cc driver." >&2
  echo "musl-env: install musl-tools (Debian/Ubuntu) or the equivalent for a" >&2
  echo "musl-env: reproducible static build with ring's C and assembly sources." >&2
fi
