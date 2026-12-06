#!/usr/bin/env bash
# Package the agent, web client, and license files into a relocatable archive.
#
# Usage: scripts/package.sh <binary> <target-triple> <output-dir>
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: $0 <binary> <target-triple> <output-dir>" >&2
  exit 2
fi

binary=$1
target=$2
output_dir=$3
repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

if [[ ! -f $binary ]]; then
  echo "binary not found: $binary" >&2
  exit 1
fi

if [[ ! -f $repo_root/web/dist/index.html ]]; then
  echo "web/dist/index.html is missing; run the web build first" >&2
  exit 1
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

install -m 755 "$binary" "$stage/osib-agent"
cp -r "$repo_root/web/dist" "$stage/web"
cp "$repo_root/README.md" "$stage/README.md"
cp "$repo_root/LICENSE-MIT" "$stage/LICENSE-MIT"
cp "$repo_root/LICENSE-APACHE" "$stage/LICENSE-APACHE"

mkdir -p "$output_dir"
archive="$output_dir/osib-agent-${target}.tar.gz"
tar -C "$stage" -czf "$archive" .
echo "wrote $archive"
