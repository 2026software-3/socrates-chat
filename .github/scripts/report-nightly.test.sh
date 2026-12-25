#!/usr/bin/env bash
# report-nightly.sh 的測試：以假的 gh 記錄呼叫，不連 GitHub。
set -euo pipefail
cd "$(dirname "$0")"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat > "$work/gh" <<'GH'
#!/usr/bin/env bash
if [ "$1 $2" = "issue list" ]; then
  while [ "$1" != --jq ]; do shift; done
  printf '%s' "$ISSUES" | jq -r "$2"
  exit
fi
echo "$*" | sed -E 's/--body-file .*//' >> "$CALLS"
cat "${!#}" > "$BODY"
GH
chmod +x "$work/gh"
export PATH="$work:$PATH" CALLS="$work/calls" BODY="$work/body"
export RUN_URL=https://example.test/run/1 GITHUB_SHA=abc

check() { # <說明> <期望的 gh 呼叫> <內容應包含>
  [ "$(cat "$CALLS")" = "$2" ] || { echo "FAIL $1: got $(cat "$CALLS")"; exit 1; }
  grep -qF -- "$3" "$BODY" || { echo "FAIL $1: body lacks '$3'"; exit 1; }
  echo "ok $1"
  : > "$CALLS"
}

echo '- crash one' > "$work/findings.md"
export ISSUES='[{"number":7,"title":"別的 issue"}]'
./report-nightly.sh "[Fuzz] 有新發現" "$work/findings.md"
check "opens an issue" "issue create --title [Fuzz] 有新發現 --label security " "- crash one"

ISSUES='[{"number":7,"title":"別的 issue"},{"number":9,"title":"[Fuzz] 有新發現"}]'
./report-nightly.sh "[Fuzz] 有新發現" "$work/findings.md"
check "updates the open issue" "issue edit 9 " "https://example.test/run/1"

./report-nightly.sh "[Fuzz] 有新發現" "$work/missing.md"
check "reports an incomplete run" "issue edit 9 " "檢查沒有跑完"
