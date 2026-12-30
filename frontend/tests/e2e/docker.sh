#!/bin/sh
# 在官方 Playwright Docker image（Linux）裡跑 e2e，讓截圖與 CI 完全一致。
# 固定 linux/amd64（與 GitHub 的 ubuntu runner 相同）：Apple Silicon 上的 arm64 Chromium 字型點陣化可能略有差異。
set -eu
cd "$(dirname "$0")/../.."

version=$(node -p "require('./node_modules/@playwright/test/package.json').version")
image="mcr.microsoft.com/playwright:v${version}-noble"

if [ -n "${CI:-}" ]; then
  # CI 的主機本來就是 Linux x64，直接用主機 npm ci 裝好的 node_modules
  node_modules_volume=""
  install=""
else
  # macOS／Windows 的 node_modules 帶的是主機平台的原生套件，容器裡另外裝一份（存在具名 volume，下次重用）
  node_modules_volume="socrates-chat-e2e-node-modules:/work/node_modules"
  install='lock_hash=$(sha256sum package-lock.json | cut -d" " -f1) && if [ "$(cat /work/node_modules/.package-lock.sha256 2>/dev/null || true)" != "$lock_hash" ]; then npm ci --no-audit --no-fund --loglevel=error && printf "%s" "$lock_hash" > /work/node_modules/.package-lock.sha256; fi &&'
fi

exec docker run --rm --init --ipc=host --platform linux/amd64 \
  -e CI -e GITHUB_ACTIONS \
  -v "$PWD":/work -v "$PWD/../docs/api/openapi.json":/docs/api/openapi.json:ro \
  ${node_modules_volume:+-v "$node_modules_volume"} -w /work \
  "$image" \
  sh -c "$install npx playwright test \"\$@\"" playwright-e2e "$@"
