#!/bin/sh
# The SHELL tests see (scripts/test-seal.sh): it drops the login, alone or inside `-lc` (the
# product's kg check), so a test never reads the machine's profile or finds its own programs.
for arg; do
  shift
  case $arg in
    -l | --login) ;;
    -lc) set -- "$@" "-c" ;;
    *) set -- "$@" "$arg" ;;
  esac
done
exec /bin/sh "$@"
