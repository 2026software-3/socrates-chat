#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
BRANCH=deploy/msi-cubi-intel

mkdir "$TMP/bin"
cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
case "$*" in
  "release view "*) [[ "$3" == "${FAKE_RELEASE:-}" ]] ;;
  "release create "*)
    echo "$*" >"$FAKE_DIR/create"
    while [[ $# -gt 0 ]]; do [[ "$1" == --notes-file ]] && cp "$2" "$FAKE_DIR/notes"; shift; done ;;
  *) echo "unexpected gh call: $*" >&2; exit 1 ;;
esac
FAKE
chmod +x "$TMP/bin/gh"

failures=0
check() { if [[ "$2" -eq 0 ]]; then echo "ok   $1"; else echo "FAIL $1"; sed 's/^/     /' "$TMP/out"; failures=$((failures + 1)); fi; }
has() { grep -qF -- "$2" "$TMP/$1" 2>/dev/null; }
run() {
  rm -f "$TMP/create" "$TMP/notes" "$TMP/result"
  (cd "$TMP/repo" && env PATH="$TMP/bin:$PATH" FAKE_DIR="$TMP" GH_TOKEN=t REPO=o/r TODAY=2026.12.25 RESULT_FILE="$TMP/result" "$@" "$HERE/create-release.sh") >"$TMP/out" 2>&1
}
commit() {
  mkdir -p "$(dirname "$TMP/repo/$1")"; echo "$2" >>"$TMP/repo/$1"
  git -C "$TMP/repo" add -A; git -C "$TMP/repo" commit -q -m "$2"; git -C "$TMP/repo" rev-parse HEAD
}

git init -q --bare "$TMP/origin.git"
git init -q -b "$BRANCH" "$TMP/repo"
git -C "$TMP/repo" remote add origin "$TMP/origin.git"
first=$(commit a "feat: first")
git -C "$TMP/repo" push -q origin "$BRANCH"

run DEPLOY_SHA="$first"
check "first release: tag is the date" "$([[ $? -eq 0 ]] && has create "release create v2026.12.25 " && has create "--target $first"; echo $?)"
check "first release: result file has the tag" "$(has result "tag=v2026.12.25"; echo $?)"
check "first release: no changelog" "$(has notes "第一個以 GitHub Release"; echo $?)"

git -C "$TMP/repo" tag v2026.12.25 "$first"
run DEPLOY_SHA="$first" FAKE_RELEASE=v2026.12.25
check "same commit again: nothing created, tag reported" "$([[ ! -f "$TMP/create" ]] && has result "tag=v2026.12.25"; echo $?)"
run DEPLOY_SHA="$first"
check "tag exists but the release does not: finish it" "$(has create "release create v2026.12.25 "; echo $?)"

commit backend/migrations/2_new.sql "feat(db): add a table (#2)" >/dev/null
commit b "fix!: change the reply (#3)" >/dev/null
second=$(commit c "chore(deps): bump @types/node (#4)")
unpushed=$second
run DEPLOY_SHA="$unpushed"
code=$?
check "commit not on the production branch: refused" "$([[ "$code" -ne 0 && ! -f "$TMP/create" ]]; echo $?)"

git -C "$TMP/repo" push -q origin "$BRANCH"
run DEPLOY_SHA="$second" IMAGE_REF=ghcr.io/o/r@sha256:abc DEPLOY_URL=https://example.test/run/1
check "second release on the same day gets .2" "$(has create "release create v2026.12.25.2 "; echo $?)"
check "notes: image, deploy run, migration, compare link" "$(has notes "ghcr.io/o/r@sha256:abc" && has notes "https://example.test/run/1" && has notes "backend/migrations/2_new.sql" && has notes "compare/v2026.12.25...v2026.12.25.2"; echo $?)"
check "notes: grouped by type" "$(has notes "### 新功能" && has notes "### 不相容變更" && has notes "### 修正" && has notes "### 其他"; echo $?)"
check "notes: earlier commits are not repeated" "$(! has notes "feat: first"; echo $?)"
check "notes: package names do not mention accounts" "$(! has notes "@types/node" && has notes "@&#8203;types/node"; echo $?)"

run DEPLOY_SHA="$second" LATEST=false
check "recording an older deployment does not make it the latest" "$(has create "--latest=false"; echo $?)"

run DEPLOY_SHA="$second" DRY_RUN=true
check "dry run: prints only" "$([[ ! -f "$TMP/create" && ! -f "$TMP/result" ]] && has out "v2026.12.25.2"; echo $?)"

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
