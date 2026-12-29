#!/usr/bin/env bash
# approval.sh 的測試：以假的 gh 提供審查、label 與 team 成員，檢查寫出的 commit status 與結束代碼。
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/approval.sh

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
cat >"$work/bin/gh" <<'GH'
#!/usr/bin/env bash
[[ "$1" == api ]] || exit 2
for arg in "$@"; do
  case "$arg" in
    state=*) state=${arg#state=} ;;
    context=*) context=${arg#context=} ;;
    repos/*/statuses/*) sha=${arg##*/} ;;
    repos/*/commits/abc123/pulls) exec cat "$WORK/pulls" ;;
    repos/*/pulls/*/reviews)
      [[ "$arg" == repos/org/repo/pulls/7/reviews ]] || { echo "wrong PR: $arg" >&2; exit 1; }
      [[ ! -e "$WORK/reviews-broken" ]] || { echo "gh: Server Error (HTTP 502)" >&2; exit 1; }
      exec cat "$WORK/reviews" ;;
    repos/*/issues/*/labels) exec cat "$WORK/labels" ;;
    orgs/*/teams/*/memberships/*)
      [[ "$GH_TOKEN" == team-token ]] || { echo "gh: Forbidden (HTTP 403)" >&2; exit 1; }
      member=${arg#orgs/*/teams/}
      grep -qx "$member" "$WORK/members" || { echo "gh: Not Found (HTTP 404)" >&2; exit 1; }
      echo active; exit 0 ;;
  esac
done
echo "$sha $context $state" >>"$WORK/statuses"
GH
chmod +x "$work/bin/gh"

export WORK=$work PATH="$work/bin:$PATH"
export GH_TOKEN=repo-token ORG=org REPO=org/repo PR=7 HEAD_SHA=abc123 RUN_URL=https://example.test/run MAINTAINERS="Ann Bob"

expect() { # <說明> <期望最後的 state> <期望 exit code>；情境先寫進 $work
  local code=0 want
  : >"$work/statuses"
  "$script" >"$work/out" 2>&1 || code=$?
  want="abc123 Reviewer approval pending"$'\n'"abc123 Reviewer approval $2"
  if [[ "$(cat "$work/statuses")" != "$want" || "$code" != "$3" ]]; then
    echo "FAIL $1: exit $code, statuses:"; cat "$work/statuses" "$work/out"; exit 1
  fi
  echo "ok $1"
}
given() { # <審查> <label> <team 成員>
  rm -f "$work/reviews-broken"
  printf '%b' "$1" >"$work/reviews"; printf '%b' "$2" >"$work/labels"; printf '%b' "$3" >"$work/members"
  export TEAM_READ_TOKEN=team-token
}

given "" "backend\n" ""
expect "no review yet is pending, not a failure" pending 0
given "Ann APPROVED\n" "" ""
expect "a maintainer approval passes" success 0
given "Ann APPROVED\nAnn CHANGES_REQUESTED\n" "" ""
expect "a later change request replaces the approval" pending 0
given "Ann APPROVED\nAnn DISMISSED\n" "" ""
expect "a dismissed approval does not count" pending 0
given "Cat APPROVED\n" "" "backend/memberships/Cat\n"
expect "a team member without a matching label does not count" pending 0
given "Cat APPROVED\n" "docs\nbackend\n" "backend/memberships/Cat\n"
expect "a member of the labelled team passes" success 0
given "Cat APPROVED\n" "database\n" "db/memberships/Cat\n"
expect "the database label maps to the db team" success 0
given "Cat APPROVED\n" "frontend\n" "backend/memberships/Cat\n"
expect "a member of another team does not count" pending 0
given "Cat APPROVED\n" "backend\n" "backend/memberships/Cat\n"
export TEAM_READ_TOKEN=
expect "a missing team token is an error" error 1
given "Cat APPROVED\n" "backend\n" "backend/memberships/Cat\n"
export TEAM_READ_TOKEN=expired
expect "a refused team lookup is an error" error 1
given "Ann APPROVED\n" "" ""
touch "$work/reviews-broken"
expect "an unreadable review list is an error and leaves no success behind" error 1
given "Ann APPROVED\n" "" ""
export PR=
echo 7 >"$work/pulls"
expect "a review event finds the open PR by its head commit" success 0
: >"$work/pulls" >"$work/statuses"
"$script" >"$work/out" 2>&1 || { echo "FAIL no open PR: exit $?"; cat "$work/out"; exit 1; }
[[ ! -s "$work/statuses" ]] || { echo "FAIL no open PR: wrote a status"; exit 1; }
echo "ok a commit without an open PR is skipped"
echo "all passed"
