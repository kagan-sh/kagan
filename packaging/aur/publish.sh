#!/usr/bin/env bash
# Publishes the three kagan AUR packages for one release. Runs as the user
# who holds the AUR key; AUR_BASE lets a test push to bare repositories.
set -euo pipefail

: "${GH_REPO:?}" "${TAG:?}" "${VERSION:?}"
AUR_BASE=${AUR_BASE:-ssh://aur@aur.archlinux.org}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

sums=$(curl -fsSL --retry 3 "https://github.com/$GH_REPO/releases/download/$TAG/SHA256SUMS")
sum() {
  printf '%s\n' "$sums" | awk -v f="$1" '$2 == f { print $1 }'
}
source_sha=$(curl -fsSL --retry 3 "https://github.com/$GH_REPO/archive/$TAG.tar.gz" | sha256sum | cut -d' ' -f1)

publish() {
  local name=$1
  shift
  local dir="$work/$name"
  git -c init.defaultBranch=master clone -q "$AUR_BASE/$name.git" "$dir"
  install -m 644 "$here/$name/PKGBUILD" "$dir/PKGBUILD"
  sed -i -e "s/__PKGVER__/$VERSION/g" "$dir/PKGBUILD"
  while (($#)); do
    if [ -z "$2" ]; then
      echo "no sha for $1 in $name" >&2
      exit 1
    fi
    sed -i -e "s/$1/$2/g" "$dir/PKGBUILD"
    shift 2
  done
  (cd "$dir" && makepkg --printsrcinfo > .SRCINFO)
  if grep -qE '__[A-Z0-9_]+__' "$dir/PKGBUILD"; then
    echo "$name's PKGBUILD still holds a marker" >&2
    exit 1
  fi
  git -C "$dir" add PKGBUILD .SRCINFO
  if git -C "$dir" diff --cached --quiet; then
    echo "$name is already at $VERSION"
    return
  fi
  git -C "$dir" -c user.name='kagan release' \
    -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
    commit -qm "kagan $VERSION"
  git -C "$dir" push -q origin HEAD:master
  echo "pushed $name $VERSION"
}

publish kagan __SHA_SOURCE__ "$source_sha"
publish kagan-bin \
  __SHA_DEB_X86_64__ "$(sum "kagan_${VERSION}_amd64.deb")" \
  __SHA_DEB_AARCH64__ "$(sum "kagan_${VERSION}_arm64.deb")"
publish kagan-appimage \
  __SHA_APPIMAGE_X86_64__ "$(sum "kagan_${VERSION}_x86_64.AppImage")" \
  __SHA_APPIMAGE_AARCH64__ "$(sum "kagan_${VERSION}_aarch64.AppImage")"
