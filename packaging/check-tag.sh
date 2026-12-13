#!/usr/bin/env bash
# Checks that a release tag names the version in Cargo.toml.
#
#   packaging/check-tag.sh v1.0.0
#
# The tag is "v" and the version. A version that ends in ".0" may leave
# that out, so v1.0 is a fine tag for version 1.0.0.
set -euo pipefail
tag="${1:?usage: check-tag.sh TAG}"
cd "$(dirname "$0")/.."
version="$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)"
if [ "$tag" = "v$version" ] || [ "$tag" = "v${version%.0}" ]; then
  echo "The tag $tag names version $version."
else
  echo "The tag $tag does not name $version, the version in Cargo.toml."
  echo "Set the version in Cargo.toml first, then tag that commit."
  exit 1
fi
