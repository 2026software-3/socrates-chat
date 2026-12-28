#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

failures=0
check() { if [[ "$2" == "$3" ]]; then echo "ok   $1"; else echo "FAIL $1 (want '$3', got '$2')"; failures=$((failures + 1)); fi; }

mkdir "$TMP/bin" "$TMP/repo"
cat >"$TMP/bin/docker" <<'FAKE'
#!/usr/bin/env bash
[[ -n "${FAKE_DIGEST:-}" ]] || exit 1
echo "$FAKE_DIGEST"
FAKE
cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_CALLS"
[[ -n "${FAKE_REF:-}" && "$*" == *"--source-ref $FAKE_REF "* ]] || exit 1
echo "$FAKE_SOURCE"
FAKE
chmod +x "$TMP/bin/"*
export PATH="$TMP/bin:$PATH" FAKE_CALLS="$TMP/calls" IMAGE=ghcr.io/o/r REPO=o/r
: >"$FAKE_CALLS"

cd "$TMP/repo" || exit 1
git init -q
mkdir -p backend frontend docs/api
for f in Dockerfile .dockerignore backend/a frontend/a docs/api/openapi.json; do echo 1 >"$f"; done
commit() { git add -A && git commit -q -m x && git rev-parse HEAD; }
old=$(commit)
echo 2 >backend/a; built=$(commit)
echo note >docs/note.md; current=$(commit)

key() { "$HERE/image-content-key.sh" "$1"; }
check "key: unrelated files do not change it" "$(key "$current")" "$(key "$built")"
check "key: backend changes it" "$([[ "$(key "$old")" != "$(key "$built")" ]] && echo differs)" differs
git rm -q -r frontend; broken=$(commit)
check "key: a missing input is an error" "$(key "$broken" 2>/dev/null || echo error)" error

KEY=$(key "$current"); export KEY
D="sha256:$(printf 'a%.0s' {1..64})"
reuse() { env "$@" "$HERE/image-reuse.sh" 2>/dev/null; }
STAGING=refs/heads/deploy/msi-cubi-staging
check "no candidate: build" "$(reuse A=1)" ""
check "attested by staging with the same content: reuse" "$(reuse FAKE_DIGEST="$D" FAKE_REF=$STAGING FAKE_SOURCE="$built")" "$D"
check "one of several attested commits matches: reuse" "$(reuse FAKE_DIGEST="$D" FAKE_REF=$STAGING FAKE_SOURCE="$old $built")" "$D"
check "tag moved to an older genuine image: build" "$(reuse FAKE_DIGEST="$D" FAKE_REF=$STAGING FAKE_SOURCE="$old")" ""
check "attested on an unprotected branch: build" "$(reuse FAKE_DIGEST="$D" FAKE_REF=refs/heads/evil FAKE_SOURCE="$built")" ""
check "no attestation: build" "$(reuse FAKE_DIGEST="$D")" ""
check "only image.yml may sign" "$(grep -vc -- '--signer-workflow o/r/.github/workflows/image.yml' "$FAKE_CALLS")" 0

# Every path the Dockerfile copies from the build context must be part of the key.
missing=""
while read -r src; do
  case "$src" in Dockerfile | backend/* | frontend/* | docs/api/openapi.json) ;; *) missing="$missing $src" ;; esac
done < <(awk '/^(COPY|ADD) / && !/--from=/ { for (i = 2; i < NF; i++) if ($i !~ /^(--|https:)/) print $i }' "$HERE/../../Dockerfile")
check "key covers every COPY source" "$missing" ""

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
