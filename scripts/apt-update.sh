#!/bin/sh
# Hosted Ubuntu runners fetch through the azure mirror, which stalls a package download for
# minutes at a time. archive.ubuntu.com answered in every trial, so point apt there before
# touching the index, not after a failure that a stalled download never causes.
set -eu
for source in /etc/apt/sources.list.d/ubuntu.sources /etc/apt/sources.list /etc/apt/apt-mirrors.txt; do
  if [ -f "$source" ]; then
    sudo sed -i \
      -e 's|http://azure.archive.ubuntu.com/ubuntu|http://archive.ubuntu.com/ubuntu|g' \
      -e 's|mirror+file:/etc/apt/apt-mirrors.txt|http://archive.ubuntu.com/ubuntu/|g' \
      "$source"
  fi
done
sudo timeout 180 apt-get -o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30 update
