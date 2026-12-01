#!/usr/bin/env bash
# Tests commitlint.config.mjs against messages that really failed the "Conventional Commits" check:
# long body/footer lines (Chinese text, URLs, dependabot) and bot-written messages must pass,
# while a missing or unknown type must still fail. Needs network for npx (same packages as the PR title check).
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
failures=0
LONG="$(printf 'x%.0s' $(seq 1 150))"

lint() { # message -> exit status of commitlint
  printf '%s\n' "$1" | npx --yes -p @commitlint/cli -p @commitlint/config-conventional \
    commitlint --config "$ROOT/commitlint.config.mjs" >/dev/null 2>&1
}
expect() { # name, want ("pass"|"fail"), message
  lint "$3"
  local got=$?
  if { [[ "$2" == pass ]] && [[ $got -eq 0 ]]; } || { [[ "$2" == fail ]] && [[ $got -ne 0 ]]; }; then
    echo "ok   - $1"
  else
    echo "FAIL - $1 (wanted $2, commitlint exited $got)"
    failures=$((failures + 1))
  fi
}

expect "plain conventional commit passes" pass "feat(frontend): 重新分組改為背景工作"
expect "body line over 100 characters passes" pass "$(printf 'chore(deps): bump react-router\n\n%s' "$LONG")"
expect "footer line over 100 characters passes" pass "$(printf 'feat(frontend): 重新分組改為背景工作\n\nBody.\n\nCo-Authored-By: %s' "$LONG")"
expect "CodeQL autofix commit passes (written by a bot, no type)" pass "$(printf "Potential fix for pull request finding 'CodeQL / Cleartext logging of sensitive information'\n\n%s" "$LONG")"
expect "old 'merge:' commit on a deploy branch passes" pass "merge: origin/main (到 073e482) 併入 deploy/msi-cubi-intel"
expect "a human message without a type still fails" fail "Remove comment on request timing in ai-settings-page test"
expect "an unknown type still fails" fail "wip: try something"
expect "an empty subject still fails" fail "feat(frontend):"

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
