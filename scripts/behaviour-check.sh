#!/bin/sh
# A feat or fix pull request that changes kg-core or kg-domain product code also changes
# docs/behaviour.md, or its body has a line starting `Behaviour: unchanged` with the reason.
# Changed paths on stdin; TITLE and BODY in the environment.
set -eu

case ${TITLE:-} in
  feat:* | feat\(* | feat!* | fix:* | fix\(* | fix!*) ;;
  *)
    cat > /dev/null
    exit 0
    ;;
esac

code=0
doc=0
while IFS= read -r path; do
  case $path in
    docs/behaviour.md) doc=1 ;;
    crates/core/src/*tests* | crates/domain/src/*tests* | *_test.rs) ;;
    crates/core/src/*.rs | crates/domain/src/*.rs) code=1 ;;
  esac
done

if [ "$code" -eq 0 ] || [ "$doc" -eq 1 ]; then
  exit 0
fi
if printf '%s\n' "${BODY:-}" | grep -q '^Behaviour: unchanged'; then
  exit 0
fi
echo "behaviour-check: this $(printf '%s' "$TITLE" | cut -d: -f1) changes kg-core or kg-domain code but not docs/behaviour.md." >&2
echo "behaviour-check: say the new behaviour there, or add a body line 'Behaviour: unchanged, <why>'." >&2
exit 1
