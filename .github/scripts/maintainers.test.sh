#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

sorted_words() { tr ' ' '\n' | sed '/^$/d' | sort -u; }

approval_maintainers="$(sed -n 's/^ *MAINTAINERS: *//p' "$ROOT/.github/workflows/approval.yml" | sorted_words)"
if [[ -z "$approval_maintainers" ]]; then
  echo "FAIL - approval.yml has no MAINTAINERS"
  exit 1
fi

failures=0
while read -r path owners; do
  codeowners="$(tr -d '@' <<<"$owners" | sorted_words)"
  if [[ "$codeowners" == "$approval_maintainers" ]]; then
    echo "ok   - CODEOWNERS $path matches approval.yml MAINTAINERS"
  else
    echo "FAIL - CODEOWNERS $path owners ($(echo $codeowners)) differ from approval.yml MAINTAINERS ($(echo $approval_maintainers))"
    failures=$((failures + 1))
  fi
done < <(grep -Ev '^\s*(#|$)' "$ROOT/.github/CODEOWNERS")

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
