#!/bin/sh
# nextest runs every test through this on macOS and Linux, here and in CI, so a Mac
# run sees what a CI runner sees: no git config, no installed agent, no login PATH,
# no kagan thread around it, /tmp as the temp folder, UTC and a C.UTF-8 locale.
# Usage (nextest does this): test-seal.sh <test binary> [args]
set -eu

root=/tmp/kagan-test.${NEXTEST_RUN_ID%%-*}
[ -d "$root/home" ] || mkdir -p "$root/home"
[ -f "$root/gitconfig" ] || : >"$root/gitconfig"

# Cargo and rustup find their homes through HOME, which changes below.
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
if [ -x "$CARGO_HOME/bin/cargo" ]; then
  cargo_dir=$CARGO_HOME/bin
else
  cargo=$(command -v cargo || true)
  cargo_dir=${cargo:+${cargo%/*}}
fi
export PATH="${cargo_dir:+$cargo_dir:}/usr/bin:/bin:/usr/sbin:/sbin"
export HOME="$root/home" TMPDIR=/tmp TZ=UTC LANG=C.UTF-8
export GIT_CONFIG_GLOBAL="$root/gitconfig" GIT_CONFIG_NOSYSTEM=1
# A plain sh -l reads /etc/paths.d, which can name Homebrew's folder of agents.
case $0 in
  /*) dir=${0%/*} ;;
  */*) dir=$PWD/${0%/*} ;;
  *) dir=$PWD ;;
esac
export SHELL="$dir/test-shell.sh"
unset LC_ALL LC_CTYPE XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME XDG_RUNTIME_DIR
# The GPUI test macro reads these to change its seeds and how often a test runs.
unset SEED ITERATIONS

# A kagan thread exports its ids and socket; a test must not act on them.
# KG_UPDATE_CLI, KG_UPDATE_KEYS and KG_UPDATE_SCHEMAS are the developer's switches that rewrite fixtures and the book.
case $(export -p) in
  *" KG_"*|*" KAGAN_"*)
    for name in $(env | sed -nE 's/^((KG|KAGAN)_[A-Za-z0-9_]*)=.*/\1/p'); do
      case $name in KG_UPDATE_CLI | KG_UPDATE_KEYS | KG_UPDATE_SCHEMAS) ;; *) unset "$name" ;; esac
    done
    ;;
esac
# A sealed test must never start a detached app behind its back; a test that needs one clears
# KG_NO_START and owns the child.
export KG_NO_START=1

exec "$@"
