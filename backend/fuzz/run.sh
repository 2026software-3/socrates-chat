#!/usr/bin/env bash
# 用法：backend/fuzz/run.sh [每個 target 的秒數] [target ...]
# 需要 cargo-fuzz，以及指向拋棄式 PostgreSQL 的 DATABASE_URL。
# 遇到 crash 會繼續跑，最後彙整到 fuzz/artifacts/findings.md；有任何發現時結束碼為 1。
set -euo pipefail
cd "$(dirname "$0")/.."

seconds=${1:-60}
shift || true
targets=("$@")
if [ ${#targets[@]} -eq 0 ]; then
  list=$(cargo fuzz list)
  mapfile -t targets <<< "$list"
fi

cp Cargo.lock fuzz/Cargo.lock
# 預編譯的 cargo-fuzz 是 musl 版，不指定的話會改建 musl target
host=$(rustc -vV | sed -n 's/^host: //p')
cargo fuzz build --sanitizer none --target "$host"

# 直接跑執行檔：cargo fuzz run 會替每個 crash 再執行一次 target，crash 多時很慢
bin_dir=fuzz/target/$host/release

export RUST_LOG=off
findings=fuzz/artifacts/findings.md
mkdir -p fuzz/artifacts
: > "$findings"

# 重跑 crash 輸入取得錯誤訊息；去掉 id 與 query，同一個錯誤只列一次
max_described=30
describe() {
  { "$bin_dir/$1" -timeout=30 -rss_limit_mb=4096 "$2" 2>&1 || true; } \
    | sed -E 's/\?[^ ]*//; s/[0-9a-f]{8}-[0-9a-f-]{27}/{id}/g' \
    | awk '
        /panicked at / { sub(/.*panicked at /, ""); place = $0; getline; print place " " $0; found = 1; exit }
        /ERROR: libFuzzer: (timeout|out-of-memory)/ { sub(/.*libFuzzer: /, ""); print; found = 1; exit }
        END { if (!found) print "not reproduced when run alone" }'
}

for target in "${targets[@]}"; do
  echo "::group::$target"
  artifacts="fuzz/artifacts/$target"
  rm -rf "$artifacts"
  mkdir -p "$artifacts" "fuzz/corpus/$target"
  options=(-fork=1 -ignore_crashes=1 -ignore_timeouts=1 -ignore_ooms=1 -artifact_prefix="$artifacts/"
    -max_total_time="$seconds" -timeout=30 -rss_limit_mb=4096 -max_len=8192)
  dict="fuzz/dictionaries/$target.dict"
  if [ -f "$dict" ]; then options+=(-dict="$dict"); fi
  status=0
  "$bin_dir/$target" "${options[@]}" "fuzz/corpus/$target" "fuzz/seeds/$target" || status=$?

  inputs=("$artifacts"/*)
  if [ -e "${inputs[0]}" ]; then
    echo "- \`$target\`: ${#inputs[@]} crash inputs" >> "$findings"
    for input in "${inputs[@]:0:max_described}"; do
      printf '%s\t%s\n' "$(describe "$target" "$input")" "$(basename "$input")"
    done | sort -t$'\t' -u -k1,1 | sed -E 's/^(.*)\t(.*)$/  - \1 (`\2`)/' >> "$findings"
  elif [ "$status" -ne 0 ]; then
    echo "- \`$target\`: exited with status $status, see the log" >> "$findings"
  fi
  echo "::endgroup::"
done

if [ -s "$findings" ]; then
  cat "$findings"
  echo "::error::fuzzing found problems; crash inputs are in backend/fuzz/artifacts/"
  exit 1
fi
echo "no crash in: ${targets[*]}"
