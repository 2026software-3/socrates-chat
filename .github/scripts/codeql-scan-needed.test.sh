#!/usr/bin/env bash
# codeql-scan-needed.sh 的測試：在暫存 repo 建立 PR 的合併 commit，檢查會掃哪些語言。
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/codeql-scan-needed.sh

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@example.test
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@example.test
git init -q -b main
mkdir -p backend/src
echo base > backend/src/old.rs
echo base > README.md
git add . && git commit -qm base

merge_pr() { # <PR 分支>：base 在 PR 開出後又前進，合併 commit 的差異不能算進 base 自己的改動
  git switch -q main
  echo "$RANDOM" >> scripts-on-main.py
  git add . && git commit -qm "main moves on"
  git switch -q --detach main
  git merge -q --no-ff -m merge "$1"
}

expect() { # <說明> <期望會掃的語言>
  local language scanned=()
  for language in actions javascript-typescript python rust; do
    if [ "$("$script" "$language")" = true ]; then scanned+=("$language"); fi
  done
  [ "${scanned[*]}" = "$2" ] || { echo "FAIL $1: got '${scanned[*]}', want '$2'"; exit 1; }
  echo "ok $1"
}

changed() { # <說明> <期望會掃的語言> <改到的檔案...>
  local description=$1 want=$2 file
  shift 2
  git switch -q -C pr main
  for file in "$@"; do
    mkdir -p "$(dirname "$file")"
    echo changed >> "$file"
  done
  git add . && git commit -qm pr
  merge_pr pr
  expect "$description" "$want"
}

all="actions javascript-typescript python rust"
changed "docs only" "" README.md docs/ops/verification.md docs/design/figma.png
changed "migration and compose only" "" backend/migrations/1_init.sql docker-compose.yml
changed "npm lockfile only" "" frontend/package-lock.json
changed "rust source" "rust" backend/src/main.rs
changed "rust source at the root" "rust" build.rs
changed "cargo lockfile" "rust" backend/Cargo.lock
changed "cargo manifest" "rust" backend/fuzz/Cargo.toml
changed "rust toolchain" "rust" backend/rust-toolchain.toml
changed "typescript" "javascript-typescript" frontend/src/pages/Home.tsx
changed "javascript outside frontend" "javascript-typescript" scripts/figma-map/build.mjs
changed "html prototype" "javascript-typescript" prototypes/a-plaza/index.html
changed "typescript config" "javascript-typescript" frontend/tsconfig.app.json
changed "python" "python" docker/cascade/server.py
changed "non-ASCII file name" "python" "scripts/評估.py"
changed "workflow" "actions" .github/workflows/ci.yml
changed "composite action" "actions" .github/actions/setup/action.yml
changed "zizmor config is not a workflow" "" .github/zizmor.yml
changed "backend, frontend and docs" "javascript-typescript rust" backend/src/lib.rs frontend/src/main.ts README.md
changed "this workflow" "$all" .github/workflows/codeql.yml
changed "this script" "$all" .github/scripts/codeql-scan-needed.sh

git switch -q -C pr main
git rm -q backend/src/old.rs && git commit -qm delete
merge_pr pr
expect "deleted rust file" "rust"

git switch -q -C pr main
git mv backend/src/old.rs backend/src/old.txt && git commit -qm rename
merge_pr pr
expect "rust file renamed to another type" "rust"

git switch -q -C pr main
echo first > a.py && git add . && git commit -qm "touch python"
echo second > b.md && git add . && git commit -qm "touch docs last"
merge_pr pr
expect "python in an earlier commit of the PR" "python"

if "$script" swift 2> /dev/null; then echo "FAIL unknown language must fail"; exit 1; fi
echo "ok unknown language fails"
git switch -q --orphan lonely && git commit -q --allow-empty -m root
if "$script" rust 2> /dev/null; then echo "FAIL missing base must fail"; exit 1; fi
echo "ok missing base fails"
