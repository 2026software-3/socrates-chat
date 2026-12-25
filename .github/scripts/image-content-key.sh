#!/usr/bin/env bash
# Usage: image-content-key.sh <commit>
# Prints a key for everything the Dockerfile can COPY. Two commits with the same key build the same app image,
# so an image tested on staging can be promoted instead of rebuilt. Keep INPUTS in step with Dockerfile/.dockerignore
# (image-reuse.test.sh checks the COPY sources).
set -euo pipefail

INPUTS=(Dockerfile .dockerignore backend frontend docs/api/openapi.json)

commit="${1:?commit is required}"
objects=$(for path in "${INPUTS[@]}"; do printf '%s %s\n' "$path" "$(git rev-parse --verify --quiet "$commit:$path" || echo MISSING)"; done)
if grep -q ' MISSING$' <<<"$objects"; then
  echo "image input missing in $commit: $(grep ' MISSING$' <<<"$objects")" >&2
  exit 1
fi
sha256sum <<<"$objects" | cut -c1-40
