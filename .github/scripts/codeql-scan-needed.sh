#!/usr/bin/env bash
# 判斷 PR 有沒有改到 CodeQL 某個語言會讀的檔案，印出 true 或 false。
# 在 PR 的合併 commit 上執行：HEAD^1 是 base，兩者的差異就是整個 PR 的改動。
# 用法：codeql-scan-needed.sh <CodeQL 語言>
set -euo pipefail

case "$1" in
  actions)
    paths=('.github/workflows/*.yml' '.github/workflows/*.yaml' '**/action.yml' '**/action.yaml')
    ;;
  javascript-typescript)
    paths=('**/*.js' '**/*.jsx' '**/*.mjs' '**/*.cjs' '**/*.ts' '**/*.tsx' '**/*.mts' '**/*.cts'
      '**/*.html' '**/*.htm' '**/*.vue' '**/package.json' '**/tsconfig*.json')
    ;;
  python)
    paths=('**/*.py')
    ;;
  rust)
    paths=('**/*.rs' '**/Cargo.toml' '**/Cargo.lock' '**/.cargo/config.toml'
      '**/rust-toolchain' '**/rust-toolchain.toml')
    ;;
  *)
    echo "不支援的語言：$1" >&2
    exit 2
    ;;
esac
# 掃描方式本身改了，每個語言都要重掃
paths+=('.github/workflows/codeql.yml' '.github/scripts/codeql-scan-needed.sh' '.github/codeql/**')

status=0
git diff --quiet HEAD^1 HEAD -- "${paths[@]/#/:(top,glob)}" || status=$?
case "$status" in
  0) echo false ;;
  1) echo true ;;
  *) exit "$status" ;;
esac
