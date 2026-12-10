#!/bin/sh
# The SHELL tests see (scripts/test-seal.sh): a login shell that keeps the sealed PATH
# instead of the profile's, so a test never finds the machine's own programs.
for arg; do
  shift
  case $arg in -l | --login) ;; *) set -- "$@" "$arg" ;; esac
done
exec /bin/sh "$@"
