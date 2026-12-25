#!/usr/bin/env bash
# Env: IMAGE (ghcr.io/owner/name), REPO (owner/name), KEY (image-content-key.sh of the commit being released), GH_TOKEN
# Prints the digest of an already tested image with the same content, or nothing when a build is needed.
#
# Tags are only a hint: anyone who can write packages can move them. A candidate counts only when its attestation says
# image.yml built it for a protected branch AND the attested commit really has the same content key (otherwise an old,
# genuine image could be passed off as the new version).
set -euo pipefail

: "${IMAGE:?}" "${REPO:?}" "${KEY:?}"
HERE="$(cd "$(dirname "$0")" && pwd)"
TRUSTED_REFS=(refs/heads/deploy/msi-cubi-staging refs/heads/deploy/msi-cubi-intel refs/heads/main)

digest=$(docker buildx imagetools inspect "$IMAGE:content-$KEY" --format '{{.Manifest.Digest}}' 2>/dev/null) || exit 0
[[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || exit 0

for ref in "${TRUSTED_REFS[@]}"; do
  sources=$(gh attestation verify "oci://$IMAGE@$digest" --repo "$REPO" \
    --signer-workflow "$REPO/.github/workflows/image.yml" --source-ref "$ref" --deny-self-hosted-runners \
    --format json --jq '.[].verificationResult.signature.certificate.sourceRepositoryDigest' 2>/dev/null) || continue
  for source in $sources; do
    git cat-file -e "$source^{commit}" 2>/dev/null || git fetch --quiet --depth=1 origin "$source" 2>/dev/null || continue
    if [[ "$("$HERE/image-content-key.sh" "$source" 2>/dev/null)" == "$KEY" ]]; then
      echo "reusing $digest (built from ${source:0:12} on $ref)" >&2
      echo "$digest"
      exit 0
    fi
  done
done
echo "::warning::content-$KEY exists but its provenance could not be verified; building instead" >&2
