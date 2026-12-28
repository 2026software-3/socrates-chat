#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SCRIPT="$HERE/staging-bot-mention.sh"

failures=0
out=""
code=0

run_parse() {
  local env_overrides=("$@")
  out=$(env -i PATH="$PATH" "${env_overrides[@]}" "$SCRIPT" parse 2>&1)
  code=$?
}

run_reply() {
  local env_overrides=("$@")
  out=$(env -i PATH="$PATH" "${env_overrides[@]}" "$SCRIPT" format-reply 2>&1)
  code=$?
}

field() {
  local key="$1"
  awk -F= -v k="$key" '$1 == k { sub(/^[^=]*=/, ""); print; exit }' <<<"$out"
}

check() {
  local name="$1" failed_conditions="$2"
  if [[ "$failed_conditions" -eq 0 ]]; then
    echo "ok   - $name"
  else
    echo "FAIL - $name (exit $code)"
    echo "$out" | sed 's/^/       out: /'
    failures=$((failures + 1))
  fi
}

eq() { [[ "$1" == "$2" ]]; echo $?; }
has() { [[ "$out" == *"$1"* ]]; echo $?; }

# Ignore cases
run_parse COMMENT_BODY="@socrates-staging-sync recreate" SENDER_TYPE="Bot"
check "ignore: bot sender type" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY="@socrates-staging-sync recreate" SENDER_LOGIN="socrates-staging-sync[bot]"
check "ignore: self login" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY="等 @socrates-staging-sync 晚上跑" PR_HEAD_REF="auto/main-into-staging"
check "ignore: mid-sentence mention" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY="> @socrates-staging-sync recreate" PR_HEAD_REF="auto/main-into-staging"
check "ignore: blockquote mention" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY=$'```\n@socrates-staging-sync recreate\n```' PR_HEAD_REF="auto/main-into-staging"
check "ignore: backtick fenced code block" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY=$'~~~\n@socrates-staging-sync recreate\n~~~' PR_HEAD_REF="auto/main-into-staging"
check "ignore: tilde fenced code block" $(( code + $(eq "$(field action)" "ignore") ))

run_parse COMMENT_BODY="@socrates-staging-sync-other recreate" PR_HEAD_REF="auto/main-into-staging"
check "ignore: prefix collision" $(( code + $(eq "$(field action)" "ignore") ))

# Matching & normalization
run_parse COMMENT_BODY="@socrates-staging-sync" PR_HEAD_REF="auto/main-into-staging"
check "match: plain slug on sync PR" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "false") ))

run_parse COMMENT_BODY="@socrates-staging-sync[bot]" PR_HEAD_REF="auto/main-into-staging"
check "match: [bot] suffix" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "false") ))

run_parse COMMENT_BODY="@Socrates-Staging-Sync[bot] recreate" PR_HEAD_REF="auto/main-into-staging"
check "match: case insensitive" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))

run_parse COMMENT_BODY=$'@socrates-staging-sync\r\n' PR_HEAD_REF="auto/main-into-staging"
check "match: CRLF line ending" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "false") ))

run_parse COMMENT_BODY="@socrates-staging-sync: recreate" PR_HEAD_REF="auto/main-into-staging"
check "match: trailing ASCII colon" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))

run_parse COMMENT_BODY="@socrates-staging-sync，重開" PR_HEAD_REF="auto/main-into-staging"
check "match: trailing fullwidth comma and Chinese keyword" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))

run_parse COMMENT_BODY=$'> @socrates-staging-sync\n\n@socrates-staging-sync recreate' PR_HEAD_REF="auto/main-into-staging"
check "match: skips quote line and picks real command line" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))

run_parse BOT_SLUG="custom-sync-bot" COMMENT_BODY="@custom-sync-bot[bot] promote"
check "match: custom BOT_SLUG" $(( code + $(eq "$(field action)" "promote") + $(eq "$(field recreate)" "false") ))

# Context auto-detection
run_parse COMMENT_BODY="@socrates-staging-sync" PR_HEAD_REF="auto/main-into-staging"
check "context: PR_HEAD_REF sync" $(( code + $(eq "$(field action)" "sync") ))

run_parse COMMENT_BODY="@socrates-staging-sync" PR_BASE_REF="deploy/msi-cubi-staging"
check "context: PR_BASE_REF sync" $(( code + $(eq "$(field action)" "sync") ))

run_parse COMMENT_BODY="@socrates-staging-sync" ISSUE_BODY=$'<!-- staging-sync -->\nbody'
check "context: ISSUE_BODY marker sync" $(( code + $(eq "$(field action)" "sync") ))

run_parse COMMENT_BODY="@socrates-staging-sync" PR_HEAD_REF="auto/staging-into-intel"
check "context: PR_HEAD_REF promote" $(( code + $(eq "$(field action)" "promote") ))

run_parse COMMENT_BODY="@socrates-staging-sync" PR_BASE_REF="deploy/msi-cubi-intel"
check "context: PR_BASE_REF promote" $(( code + $(eq "$(field action)" "promote") ))

run_parse COMMENT_BODY="@socrates-staging-sync" ISSUE_BODY=$'<!-- staging-promote -->\nbody'
check "context: ISSUE_BODY marker promote" $(( code + $(eq "$(field action)" "promote") ))

run_parse COMMENT_BODY="@socrates-staging-sync" ISSUE_LABELS=$'bug\ndeploy-conflict'
check "context: deploy-conflict label" $(( code + $(eq "$(field action)" "sync") ))

run_parse COMMENT_BODY="@socrates-staging-sync" ISSUE_LABELS=$'prod-promote-conflict'
check "context: prod-promote-conflict label" $(( code + $(eq "$(field action)" "promote") ))

run_parse COMMENT_BODY="@socrates-staging-sync recreate" PR_HEAD_REF="feat/some-feature" PR_BASE_REF="main"
check "context: unrelated PR without explicit target is ambiguous" $(( code + $(eq "$(field action)" "ambiguous") ))

run_parse COMMENT_BODY="@socrates-staging-sync sync recreate" PR_HEAD_REF="feat/some-feature" PR_BASE_REF="main"
check "context: explicit sync overrides unrelated PR" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))

run_parse COMMENT_BODY="@socrates-staging-sync promote" ISSUE_LABELS=""
check "context: explicit promote overrides unrelated issue" $(( code + $(eq "$(field action)" "promote") + $(eq "$(field recreate)" "false") ))

# Recreate keywords & flags
for kw in recreate reopen fresh new 重開 重新開 重開PR 重新開PR; do
  run_parse COMMENT_BODY="@socrates-staging-sync $kw" PR_HEAD_REF="auto/main-into-staging"
  check "recreate keyword: $kw" $(( code + $(eq "$(field action)" "sync") + $(eq "$(field recreate)" "true") ))
done

sha="0123456789abcdef0123456789abcdef01234567"
run_parse COMMENT_BODY="@socrates-staging-sync promote $sha"
check "promote with sha" $(( code + $(eq "$(field action)" "promote") + $(eq "$(field recreate)" "false") + $(eq "$(field staging_sha)" "$sha") ))

run_parse COMMENT_BODY="@socrates-staging-sync promote recreate $sha"
check "promote recreate with sha" $(( code + $(eq "$(field action)" "promote") + $(eq "$(field recreate)" "true") + $(eq "$(field staging_sha)" "$sha") ))

run_parse COMMENT_BODY="@socrates-staging-sync sync $sha"
check "sync with sha returns help" $(( code + $(eq "$(field action)" "help") ))

run_parse COMMENT_BODY="@socrates-staging-sync sync promote"
check "conflicting targets return help" $(( code + $(eq "$(field action)" "help") ))

run_parse COMMENT_BODY="@socrates-staging-sync recrate" PR_HEAD_REF="auto/main-into-staging"
check "unknown token returns help with token in reason" $(( code + $(eq "$(field action)" "help") + $([[ "$(field reason)" == *"recrate"* ]]; echo $?) ))

run_parse COMMENT_BODY="@socrates-staging-sync help" PR_HEAD_REF="auto/main-into-staging"
check "help keyword returns help" $(( code + $(eq "$(field action)" "help") ))

# format-reply tests
run_reply MODE="sync" OUTCOME="created" PR_NUMBER="10" RUN_URL="https://example.test/1"
check "reply sync created" $(( code + $(has "#10") + $(has "https://example.test/1") ))

run_reply MODE="sync" OUTCOME="recreated" PR_NUMBER="11" CLOSED_PR="10" RUN_URL="https://example.test/2"
check "reply sync recreated" $(( code + $(has "#10") + $(has "#11") ))

run_reply MODE="sync" OUTCOME="updated" PR_NUMBER="11" RUN_URL="https://example.test/3"
check "reply sync updated" $(( code + $(has "#11") ))

run_reply MODE="sync" OUTCOME="up_to_date" RUN_URL="https://example.test/4"
check "reply sync up_to_date" $(( code + $(has "已是最新") ))

run_reply MODE="sync" OUTCOME="conflict" CONFLICT_ISSUE="9" RUN_URL="https://example.test/5"
check "reply sync conflict" $(( code + $(has "#9") + $(has "衝突") ))

run_reply MODE="sync" OUTCOME="failed" RUN_URL="https://example.test/6"
check "reply sync failed" $(( code + $(has "失敗") + $(has "https://example.test/6") ))

run_reply MODE="promote" OUTCOME="created" PR_NUMBER="20" RUN_URL="https://example.test/7"
check "reply promote created" $(( code + $(has "#20") + $(has "https://example.test/7") ))

run_reply MODE="promote" OUTCOME="recreated" PR_NUMBER="21" CLOSED_PR="20" RUN_URL="https://example.test/8"
check "reply promote recreated" $(( code + $(has "#20") + $(has "#21") ))

run_reply MODE="promote" OUTCOME="updated" PR_NUMBER="21" RUN_URL="https://example.test/9"
check "reply promote updated" $(( code + $(has "#21") ))

run_reply MODE="promote" OUTCOME="up_to_date" RUN_URL="https://example.test/10"
check "reply promote up_to_date" $(( code + $(has "已含") ))

run_reply MODE="promote" OUTCOME="same_content" RUN_URL="https://example.test/11"
check "reply promote same_content" $(( code + $(has "內容相同") ))

run_reply MODE="promote" OUTCOME="conflict" CONFLICT_ISSUE="19" RUN_URL="https://example.test/12"
check "reply promote conflict" $(( code + $(has "#19") + $(has "衝突") ))

run_reply MODE="promote" OUTCOME="failed" RUN_URL="https://example.test/13"
check "reply promote failed" $(( code + $(has "失敗") + $(has "https://example.test/13") ))

run_reply MODE="help" BOT_SLUG="socrates-staging-sync" REASON="無法辨識指令參數：recrate"
check "reply help" $(( code + $(has "recrate") + $(has "@socrates-staging-sync") + $(has "recreate") ))

run_reply MODE="ambiguous" BOT_SLUG="socrates-staging-sync"
check "reply ambiguous" $(( code + $(has "sync") + $(has "promote") + $(has "@socrates-staging-sync") ))

run_reply MODE="unauthorized" ACTOR="stranger"
check "reply unauthorized" $(( code + $(has "@stranger") + $(has "write") ))

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
