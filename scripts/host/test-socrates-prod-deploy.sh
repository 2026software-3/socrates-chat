#!/usr/bin/env bash
# socrates-prod-deploy 的回歸測試：用假的 git／docker／curl／sleep 驗證控制流程，不碰真實主機。
#   用法：bash scripts/host/test-socrates-prod-deploy.sh
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
WRAPPER="$HERE/socrates-prod-deploy"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

BIN="$WORK/bin"
BASE="$WORK/base"
BACKUPS="$WORK/backups"
LOG="$WORK/calls.log"
mkdir -p "$BIN" "$BASE"
: > "$LOG"
printf 'SECRET=1\nCASCADE_INTEL_TAG=intel-old\n' > "$BASE/.env"
mkdir -p "$BASE/docker/cascade-intel/npu-debs"
touch "$BASE/docker/cascade-intel/npu-debs/driver.deb"

cat > "$BIN/git" <<'STUB'
#!/usr/bin/env bash
echo "git $*" >> "$TEST_LOG"
case "$1" in
  merge-base) [ "${FAKE_ANCESTOR:-1}" = 1 ] ;;
  log) echo "${FAKE_CASCADE_COMMIT-1111111111111111111111111111111111111111}" ;;
  rev-parse)
    case "$2" in
      origin/*) echo "${FAKE_BRANCH_HEAD:-abcdef1234567890abcdef1234567890abcdef12}" ;;
      *) echo "${FAKE_HEAD:-0000000000000000000000000000000000000000}" ;;
    esac ;;
  *) exit 0 ;;
esac
STUB
cat > "$BIN/docker" <<'STUB'
#!/usr/bin/env bash
echo "docker $* | APP_IMAGE_TAG=${APP_IMAGE_TAG:-} CASCADE_INTEL_TAG=${CASCADE_INTEL_TAG:-}" >> "$TEST_LOG"
case "$1" in
  exec)
    [ "${FAKE_DUMP_FAIL:-0}" = 1 ] && exit 1
    [ "${FAKE_DUMP_EMPTY:-0}" = 1 ] && exit 0
    echo "-- fake dump"
    ;;
  pull) [ "${FAKE_PULL_FAIL:-0}" = 1 ] && exit 1 ;;
  build)
    [ "${FAKE_BUILD_FAIL:-0}" = 1 ] && [[ " $* " == *" socrates-cascade-"* ]] && exit 1
    ;;
  inspect)
    case "$*" in
      *Config.Image*) [ -n "${FAKE_RUNNING_TAG:-}" ] && echo "socrates-cascade-tts-xpu:$FAKE_RUNNING_TAG" || exit 1 ;;
      *Health.Status*) echo "${FAKE_CASCADE_HEALTH:-healthy}" ;;
      *State.Running*) echo true ;;
    esac
    ;;
  info) echo "$WORK_DOCKER_ROOT" ;;
  image)
    case "$2" in
      inspect)
        [[ "$*" == *RepoDigests* ]] && { [ "${FAKE_NO_DIGEST:-0}" = 1 ] || echo "ghcr.io/2026software-3/socrates-chat@sha256:feed"; exit 0; }
        [[ " ${FAKE_IMAGES_EXIST:-} " == *" $3 "* ]] || exit 1 ;;
      ls)
        case "$*" in
          *label=*) echo "${FAKE_LABELED_ID:-}" ;;
          *reference=socrates-cascade-*:intel-*) printf '%s\n' ${FAKE_CASCADE_TAGS:-} ;;
          *reference=socrates-cascade-*) echo "${FAKE_ANY_ID:-sha256:anyimage}" ;;
          *) for t in aaaa bbbb cccc dddd eeee ffff; do echo "socrates-ntnu-app:prod-$t"; done ;;
        esac
        ;;
    esac
    ;;
esac
exit 0
STUB
cat > "$BIN/df" <<'STUB'
#!/usr/bin/env bash
printf 'Avail\n %sG\n' "${FAKE_FREE_GB:-100}"
STUB
cat > "$BIN/gh" <<'STUB'
#!/usr/bin/env bash
echo "gh $*" >> "$TEST_LOG"
[ "${FAKE_ATTEST_FAIL:-0}" = 1 ] && exit 1
exit 0
STUB
cat > "$BIN/curl" <<'STUB'
#!/usr/bin/env bash
echo "curl $*" >> "$TEST_LOG"
[ "${FAKE_CURL_FAIL:-0}" = 1 ] && exit 22
exit 0
STUB
printf '#!/usr/bin/env bash\nexit 0\n' > "$BIN/sleep"
chmod +x "$BIN"/*

DEPLOY_BRANCH=deploy/msi-cubi-intel
GOOD_SHA=abcdef1234567890abcdef1234567890abcdef12
export TEST_LOG="$LOG" PATH="$BIN:$PATH" PROD_BASE="$BASE" BACKUP_DIR="$BACKUPS" WORK_DOCKER_ROOT="$WORK/docker-root"
CTAG=intel-111111111111   # FAKE_CASCADE_COMMIT 的前 12 碼

pass=0
fail=0
check() {
  local name="$1" want="$2" got="$3"
  if [ "$want" = "$got" ]; then
    pass=$((pass + 1))
    echo "ok   - $name"
  else
    fail=$((fail + 1))
    echo "FAIL - $name（期望 exit=$want，實際 exit=$got）"
  fi
}
ok_if() {
  local name="$1"
  shift
  if "$@"; then
    pass=$((pass + 1))
    echo "ok   - $name"
  else
    fail=$((fail + 1))
    echo "FAIL - $name"
  fi
}
run() {
  # 執行包裝腳本，回傳 exit code（不讓 set -e 中止測試）
  local rc=0
  bash "$WRAPPER" "$@" >"$WORK/out" 2>&1 || rc=$?
  echo "$rc"
}
no_docker() { ! grep -q '^docker' "$LOG"; }

# 1. 參數數量與格式
check "無參數被拒" 2 "$(run)"
check "兩個參數被拒" 2 "$(FAKE_ANCESTOR=1 run "$GOOD_SHA" extra)"
check "短 SHA 被拒" 2 "$(run abc123)"
check "大寫 SHA 被拒" 2 "$(run ABCDEF1234567890ABCDEF1234567890ABCDEF12)"
check "含特殊字元的參數被拒" 2 "$(run "$GOOD_SHA;rm")"

# 2. 不是分支 head 的 commit 必須被拒（含分支上較舊的），而且不能碰 docker（也不能備份）
: > "$LOG"
check "不是分支 head 被拒" 1 "$(FAKE_BRANCH_HEAD=1111111111111111111111111111111111111111 run "$GOOD_SHA")"
ok_if "被拒時沒有呼叫 docker" no_docker
: > "$LOG"
check "舊的祖先 commit 在沒有 rollback 旗標時被拒" 1 "$(FAKE_BRANCH_HEAD=1111111111111111111111111111111111111111 FAKE_ANCESTOR=1 run "$GOOD_SHA")"
ok_if "舊祖先被拒時沒有呼叫 docker" no_docker
: > "$LOG"
check "root 設 PROD_ALLOW_ROLLBACK=1 可回滾到祖先" 0 "$(PROD_ALLOW_ROLLBACK=1 FAKE_BRANCH_HEAD=1111111111111111111111111111111111111111 FAKE_ANCESTOR=1 FAKE_HEAD=$GOOD_SHA run "$GOOD_SHA")"
: > "$LOG"
check "rollback 旗標仍拒絕分支外的 commit" 1 "$(PROD_ALLOW_ROLLBACK=1 FAKE_ANCESTOR=0 run "$GOOD_SHA")"
ok_if "分支外被拒時沒有呼叫 docker" no_docker

# 3. 正常部署：備份、建置、以專屬 tag 啟動、健康檢查、清理
: > "$LOG"
check "分支 head 可以部署" 0 "$(FAKE_ANCESTOR=1 FAKE_HEAD=$GOOD_SHA run "$GOOD_SHA")"
ok_if "備份檔已建立且不是空的" test -n "$(find "$BACKUPS" -name 'socrates-predeploy-*.sql.gz' -size +0 | head -1)"
ok_if "取得映像並以 prod 專屬 tag 啟動" bash -c "grep -q 'APP_IMAGE_TAG=prod-abcdef123456' '$LOG' && grep -q 'docker pull' '$LOG'"
ok_if "只保留最近 5 個 prod 映像" grep -q 'docker image rm socrates-ntnu-app:prod-ffff' "$LOG"
ok_if "沒有使用 down 或 -v" bash -c "! grep -E 'docker compose.* down|docker compose.* -v( |$)' '$LOG'"
ok_if "先備份才取得映像（備份先於任何變更）" bash -c "[ \$(grep -n 'docker exec' '$LOG' | head -1 | cut -d: -f1) -lt \$(grep -n 'docker pull' '$LOG' | head -1 | cut -d: -f1) ]"

# 4. 備份失敗或備份是空的：不能建置、不能動容器
for mode in FAKE_DUMP_FAIL FAKE_DUMP_EMPTY; do
  : > "$LOG"
  rm -rf "$BACKUPS"
  check "$mode 時中止" 1 "$(env "$mode=1" FAKE_ANCESTOR=1 bash -c "bash '$WRAPPER' '$GOOD_SHA' >'$WORK/out' 2>&1; echo \$?")"
  ok_if "$mode 時沒有取得映像也沒有 compose" bash -c "! grep -E 'docker (pull|build|compose)' '$LOG'"
  ok_if "$mode 時沒有留下空備份" bash -c "[ -z \"\$(find '$BACKUPS' -name '*.sql.gz' 2>/dev/null)\" ]"
done

# 5. 健康檢查失敗必須回非零
: > "$LOG"
check "健康檢查失敗回非零" 1 "$(FAKE_CURL_FAIL=1 FAKE_ANCESTOR=1 run "$GOOD_SHA")"

# 6. 缺少 .env 要失敗，而且不能碰 docker
mv "$BASE/.env" "$WORK/env.bak"
: > "$LOG"
check "缺少 .env 失敗" 1 "$(FAKE_ANCESTOR=1 run "$GOOD_SHA")"
mv "$WORK/env.bak" "$BASE/.env"
ok_if "缺少 .env 時沒有呼叫 docker" no_docker


# 7. cascade 映像：沒有變動（目前的 tag 就是需要的 tag）時，不建映像、不清建置快取，tag 原樣傳給 compose
reset_state() { : > "$LOG"; printf 'SECRET=1\nCASCADE_INTEL_TAG=intel-old\n' > "$BASE/.env"; }
ALL_IMAGES="socrates-cascade-tts-xpu:$CTAG socrates-cascade-whisper-npu:$CTAG"
reset_state
check "語音服務沒有變動時可以部署" 0 "$(FAKE_RUNNING_TAG=$CTAG FAKE_IMAGES_EXIST="$ALL_IMAGES" run "$GOOD_SHA")"
ok_if "沒有建語音服務映像" bash -c "! grep -E 'docker build.*socrates-cascade' '$LOG'"
ok_if "沒有清建置快取" bash -c "! grep 'builder prune' '$LOG'"
ok_if "沒有參考已移除的 socrates-cascade-core 或 cascade-1" bash -c "! grep -E 'socrates-cascade-core|socrates-ntnu-cascade-1' '$LOG'"
ok_if "compose 帶著同一個 cascade tag" grep -q "docker compose.*up -d --no-build | APP_IMAGE_TAG=prod-.* CASCADE_INTEL_TAG=$CTAG" "$LOG"

# 8. 語音服務有變動：先建完映像才動容器，tag 用 commit SHA，建完清建置快取，.env 同步
reset_state
check "語音服務有變動時部署成功" 0 "$(FAKE_RUNNING_TAG=intel-old FAKE_FREE_GB=100 FAKE_CASCADE_TAGS='intel-old intel-older intel-oldest' run "$GOOD_SHA")"
ok_if "建了 tts，tag 是 intel-<commit 前 12 碼>" grep -q "docker build.*-t socrates-cascade-tts-xpu:$CTAG" "$LOG"
ok_if "映像帶輸入的 commit 標籤" grep -q 'label socrates.inputs=1111111111111111111111111111111111111111' "$LOG"
ok_if "建完才啟動 compose" bash -c "[ \$(grep -n 'docker build.*socrates-cascade' '$LOG' | tail -1 | cut -d: -f1) -lt \$(grep -n 'docker compose.*up -d' '$LOG' | head -1 | cut -d: -f1) ]"
ok_if "建完清建置快取" grep -q 'docker builder prune -a -f' "$LOG"
ok_if "compose 用新的 cascade tag" grep -q "docker compose.*up -d --no-build | APP_IMAGE_TAG=prod-.* CASCADE_INTEL_TAG=$CTAG" "$LOG"
ok_if ".env 的 CASCADE_INTEL_TAG 同步成新 tag，其他行不變" bash -c "grep -qx 'CASCADE_INTEL_TAG=$CTAG' '$BASE/.env' && grep -qx 'SECRET=1' '$BASE/.env'"
ok_if "舊 tag 只保留最近 2 個，正在使用的與新的不刪" bash -c "grep -q 'docker image rm socrates-cascade-tts-xpu:intel-oldest' '$LOG' && ! grep -q 'docker image rm socrates-cascade-tts-xpu:intel-old\$' '$LOG' && ! grep -q 'docker image rm socrates-cascade-tts-xpu:$CTAG' '$LOG'"

# 9. 已有相同輸入的映像（標籤相符）：只加 tag，不重建
reset_state
check "輸入沒變的映像只加 tag" 0 "$(FAKE_RUNNING_TAG=intel-old FAKE_LABELED_ID=sha256:labeled run "$GOOD_SHA")"
ok_if "用 docker tag 取代 docker build" bash -c "grep -q 'docker tag sha256:labeled socrates-cascade-tts-xpu:$CTAG' '$LOG' && ! grep -E 'docker build.*socrates-cascade' '$LOG'"

# 10. 建映像失敗：不能動任何容器，.env 不變
reset_state
check "建映像失敗時中止" 1 "$(FAKE_RUNNING_TAG=intel-old FAKE_BUILD_FAIL=1 run "$GOOD_SHA")"
ok_if "建映像失敗時沒有 compose" bash -c "! grep 'docker compose' '$LOG'"
ok_if "建映像失敗時 .env 不變" grep -qx 'CASCADE_INTEL_TAG=intel-old' "$BASE/.env"

# 11. 磁碟不夠：不建映像、不動容器
reset_state
check "磁碟空間不足時中止" 1 "$(FAKE_RUNNING_TAG=intel-old FAKE_FREE_GB=10 run "$GOOD_SHA")"
ok_if "磁碟不足時沒有建 cascade 映像也沒有 compose" bash -c "! grep -E 'docker build.*socrates-cascade' '$LOG' && ! grep 'docker compose' '$LOG'"

# 12. 換語音服務後會同時檢查 TTS 與 Whisper 兩個容器的 healthy 狀態
reset_state
check "換語音服務時檢查 tts 與 whisper 健康狀態" 0 "$(FAKE_RUNNING_TAG=intel-old run "$GOOD_SHA")"
ok_if "同時 inspect tts 與 whisper 健康狀態" bash -c "grep -q 'docker inspect -f.*Health.Status.*socrates-ntnu-cascade-tts-1' '$LOG' && grep -q 'docker inspect -f.*Health.Status.*socrates-ntnu-cascade-whisper-1' '$LOG'"

# 13. 換語音服務後它沒有變 healthy：部署要算失敗
reset_state
check "語音服務沒變 healthy 時失敗" 1 "$(FAKE_RUNNING_TAG=intel-old FAKE_CASCADE_HEALTH=unhealthy run "$GOOD_SHA")"

# 14. 主機沒有 NPU 驅動 .deb：whisper 映像不重建，沿用現有映像並加 tag，部署不被擋
rm -f "$BASE/docker/cascade-intel/npu-debs/driver.deb"
reset_state
check "缺 .deb 時仍可部署" 0 "$(FAKE_RUNNING_TAG=intel-old run "$GOOD_SHA")"
ok_if "沒有重建 whisper，改沿用現有映像" bash -c "! grep -E 'docker build.*socrates-cascade-whisper-npu' '$LOG' && grep -q 'docker tag sha256:anyimage socrates-cascade-whisper-npu:$CTAG' '$LOG'"
ok_if "缺 .deb 時有警告" grep -q 'npu-debs' "$WORK/out"
touch "$BASE/docker/cascade-intel/npu-debs/driver.deb"

# 15. 找不到任何 cascade 輸入的 commit：中止，不動容器
reset_state
check "算不出 cascade tag 時中止" 1 "$(FAKE_CASCADE_COMMIT= run "$GOOD_SHA")"
ok_if "算不出 tag 時沒有 compose" bash -c "! grep 'docker compose' '$LOG'"

# 16. 輸入清單要涵蓋各 Dockerfile 的 COPY 來源，之後新增 COPY 卻忘了改清單會在這裡失敗
REPO_ROOT="$(cd "$HERE/../.." && pwd)"
inputs_in_wrapper="$(grep -E '^  \[socrates-cascade-[a-z-]+\]="' "$WRAPPER" | grep -v dockerfile || true)"
cover_missing=""
for df in tts whisper; do
  f="$REPO_ROOT/docker/cascade-intel/$df.Dockerfile"
  while read -r src; do
    case "$src" in
      docker/cascade-intel/npu-debs/*) src=docker/cascade-intel/npu-debs ;;
    esac
    grep -q "$src" <<<"$(cat "$WRAPPER")" || cover_missing="$cover_missing $df:$src"
  done < <(awk '/^COPY / { for (i = 2; i < NF; i++) if ($i !~ /^--/) print $i }' "$f")
done
ok_if "輸入清單涵蓋 Dockerfile 的 COPY 來源（缺：${cover_missing:- 無}）" test -z "$cover_missing"

# 17. 不再依賴已刪除的 cascade-core 與 8110/health
ok_if "沒有殘留 cascade-core 或 8110 參照" bash -c "! grep -qE 'socrates-cascade-core|8110/health|core\.Dockerfile' '$WRAPPER'"

# app 映像：拉 GHCR 並驗證出處，不在主機上建置
REMOTE="ghcr.io/2026software-3/socrates-chat:sha-$GOOD_SHA"
expect() { local n="$1"; shift; if "$@"; then pass=$((pass + 1)); echo "ok   - $n"; else fail=$((fail + 1)); echo "FAIL - $n"; cat "$WORK/out" "$LOG"; fi; }
: > "$LOG"
check "拉取並驗證後部署" 0 "$(FAKE_HEAD=$GOOD_SHA run "$GOOD_SHA")"
expect "拉的是這個 commit 的映像" grep -q "docker pull --quiet $REMOTE" "$LOG"
expect "驗證綁定分支、commit 與簽署的 workflow" grep -q "gh attestation verify oci://ghcr.io/2026software-3/socrates-chat@sha256:feed .*--signer-workflow 2026software-3/socrates-chat/.github/workflows/image.yml --source-ref refs/heads/$DEPLOY_BRANCH --source-digest $GOOD_SHA --deny-self-hosted-runners" "$LOG"
expect "以驗證過的 digest 加本機 tag" grep -q "docker tag ghcr.io/2026software-3/socrates-chat@sha256:feed socrates-ntnu-app:prod-abcdef123456" "$LOG"
expect "沒有在主機上建 app 映像" bash -c "! grep -q 'docker build.*socrates-ntnu-app' '$LOG'"
expect "驗證在啟動容器之前" bash -c "[ \$(grep -n '^gh attestation' '$LOG' | head -1 | cut -d: -f1) -lt \$(grep -n 'docker compose' '$LOG' | head -1 | cut -d: -f1) ]"
for mode in FAKE_PULL_FAIL FAKE_ATTEST_FAIL FAKE_NO_DIGEST; do
  : > "$LOG"
  export "$mode=1"
  check "$mode 時中止" 1 "$(FAKE_HEAD=$GOOD_SHA run "$GOOD_SHA")"
  unset "$mode"
  expect "$mode 時沒有動容器，也沒有加 tag" bash -c "! grep -qE 'docker (compose|tag .*socrates-ntnu-app)' '$LOG'"
done
: > "$LOG"
check "root 可改在主機上建置" 0 "$(PROD_ALLOW_LOCAL_BUILD=1 FAKE_PULL_FAIL=1 FAKE_HEAD=$GOOD_SHA run "$GOOD_SHA")"
expect "主機建置時不拉映像" bash -c "grep -q 'docker build.*socrates-ntnu-app:prod-' '$LOG' && ! grep -q 'docker pull' '$LOG'"
: > "$LOG"
check "主機上已有映像時直接使用" 0 "$(FAKE_IMAGES_EXIST="socrates-ntnu-app:prod-abcdef123456" FAKE_HEAD=abcdef123456 run "$GOOD_SHA")"
expect "已有映像時不拉也不建" bash -c "! grep -qE 'docker (pull|build.*socrates-ntnu-app)' '$LOG'"

echo
echo "結果：$pass 通過，$fail 失敗"
[ "$fail" -eq 0 ]
