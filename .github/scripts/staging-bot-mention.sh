#!/usr/bin/env bash
# Parse @socrates-staging-sync[bot] comment triggers and format reply messages.
set -euo pipefail

usage_text() {
  local bot="${1:-socrates-staging-sync}"
  cat <<EOF
用法：
- \`@${bot}\`：依目前 PR／衝突 issue 自動判斷，更新既有的同步或發布 PR（沒有開啟中的 PR 則開新的）
- \`@${bot} recreate\`（或 \`重開\`／\`重新開PR\`）：關掉目前開啟中的 PR、重建分支並重新開一張新的 PR
- \`@${bot} sync [recreate]\`：手動指定執行 \`main → deploy/msi-cubi-staging\` 同步
- \`@${bot} promote [recreate] [<staging-sha>]\`：手動指定執行 \`deploy/msi-cubi-staging → deploy/msi-cubi-intel\` 發布 PR
- \`@${bot} help\`：顯示此說明
EOF
}

has_label() {
  local labels="$1" target="$2" line
  while IFS= read -r line; do
    line="${line%$'\r'}"
    [[ "$line" == "$target" ]] && return 0
  done <<<"$labels"
  return 1
}

emit_parse() {
  local action="$1" recreate="$2" staging_sha="$3" reason="$4"
  reason="${reason//$'\r'/}"
  reason="${reason//$'\n'/ }"
  printf 'action=%s\nrecreate=%s\nstaging_sha=%s\nreason=%s\n' \
    "$action" "$recreate" "$staging_sha" "$reason"
}

cmd_parse() {
  local sender_type="${SENDER_TYPE:-User}"
  local sender_login="${SENDER_LOGIN:-}"
  local bot_slug="${BOT_SLUG:-socrates-staging-sync}"
  local body="${COMMENT_BODY:-}"
  local pr_head="${PR_HEAD_REF:-}"
  local pr_base="${PR_BASE_REF:-}"
  local issue_body="${ISSUE_BODY:-}"
  local issue_labels="${ISSUE_LABELS:-}"

  local bot_lower="${bot_slug,,}"
  local sender_lower="${sender_login,,}"
  if [[ "$sender_type" == "Bot" ]] ||
    [[ "$sender_lower" == "$bot_lower" ]] ||
    [[ "$sender_lower" == "${bot_lower}[bot]" ]]; then
    emit_parse "ignore" "false" "" ""
    return 0
  fi

  body="${body//$'\r'/}"
  local prefix="@${bot_lower}"
  local prefix_bot="${prefix}[bot]"

  local in_fence=0 fence_char="" matched=0 cmd_rest=""
  local line trimmed lower rest
  while IFS= read -r line || [[ -n "$line" ]]; do
    trimmed="${line#"${line%%[![:space:]]*}"}"

    if (( in_fence )); then
      if [[ "$fence_char" == '`' && "$trimmed" =~ ^\`\`\`+[[:space:]]*$ ]] ||
        [[ "$fence_char" == '~' && "$trimmed" =~ ^~~~+[[:space:]]*$ ]]; then
        in_fence=0
        fence_char=""
      fi
      continue
    fi

    if [[ "$trimmed" == '```'* ]]; then
      in_fence=1
      fence_char='`'
      continue
    fi
    if [[ "$trimmed" == '~~~'* ]]; then
      in_fence=1
      fence_char='~'
      continue
    fi
    if [[ "$trimmed" == ">"* ]]; then
      continue
    fi

    lower="${trimmed,,}"
    if [[ "$lower" == "${prefix_bot}"* ]]; then
      rest="${trimmed:${#prefix_bot}}"
    elif [[ "$lower" == "${prefix}"* ]]; then
      rest="${trimmed:${#prefix}}"
    else
      continue
    fi

    if [[ "$rest" == "" || "$rest" == [[:space:]]* || "$rest" == ","* || "$rest" == ":"* || "$rest" == "，"* || "$rest" == "："* ]]; then
      while true; do
        rest="${rest#"${rest%%[![:space:]]*}"}"
        case "$rest" in
          ,* | :*) rest="${rest:1}" ;;
          ，*) rest="${rest#，}" ;;
          ：*) rest="${rest#：}" ;;
          *) break ;;
        esac
      done
      matched=1
      cmd_rest="$rest"
      break
    fi
  done <<<"$body"

  if (( !matched )); then
    emit_parse "ignore" "false" "" ""
    return 0
  fi

  local -a tokens=()
  if [[ -n "$cmd_rest" ]]; then
    read -ra tokens <<<"$cmd_rest"
  fi

  local explicit_target="" conflict_targets=0 recreate="false" staging_sha="" want_help=0 unknown_token=""
  local tok ltok
  for tok in "${tokens[@]}"; do
    ltok="${tok,,}"
    case "$ltok" in
      sync)
        if [[ "$explicit_target" == "promote" ]]; then
          conflict_targets=1
        else
          explicit_target="sync"
        fi
        ;;
      promote)
        if [[ "$explicit_target" == "sync" ]]; then
          conflict_targets=1
        else
          explicit_target="promote"
        fi
        ;;
      recreate | reopen | fresh | new | 重開 | 重新開 | 重開pr | 重新開pr)
        recreate="true"
        ;;
      help | -h | --help | 說明)
        want_help=1
        ;;
      *)
        if [[ "$ltok" =~ ^[0-9a-f]{40}$ ]] && [[ -z "$staging_sha" ]]; then
          staging_sha="$ltok"
        else
          unknown_token="$tok"
          break
        fi
        ;;
    esac
  done

  if (( want_help )); then
    emit_parse "help" "false" "" ""
    return 0
  fi
  if (( conflict_targets )); then
    emit_parse "help" "false" "" "不能同時指定 sync 與 promote。"
    return 0
  fi
  if [[ -n "$unknown_token" ]]; then
    emit_parse "help" "false" "" "無法辨識指令參數：${unknown_token}"
    return 0
  fi

  local target="$explicit_target"
  if [[ -z "$target" ]]; then
    local sync_ctx=0 promote_ctx=0
    if [[ "$pr_head" == "auto/main-into-staging" ]] ||
      [[ "$pr_base" == "deploy/msi-cubi-staging" ]] ||
      [[ "$issue_body" == *"<!-- staging-sync -->"* ]] ||
      has_label "$issue_labels" "deploy-conflict"; then
      sync_ctx=1
    fi
    if [[ "$pr_head" == "auto/staging-into-intel" ]] ||
      [[ "$pr_base" == "deploy/msi-cubi-intel" ]] ||
      [[ "$issue_body" == *"<!-- staging-promote -->"* ]] ||
      has_label "$issue_labels" "prod-promote-conflict"; then
      promote_ctx=1
    fi
    if (( sync_ctx && !promote_ctx )); then
      target="sync"
    elif (( promote_ctx && !sync_ctx )); then
      target="promote"
    fi
  fi

  if [[ -n "$staging_sha" && "$target" != "promote" ]]; then
    emit_parse "help" "false" "" "staging SHA 僅能搭配 promote 使用。"
    return 0
  fi

  if [[ -z "$target" ]]; then
    emit_parse "ambiguous" "$recreate" "" ""
    return 0
  fi

  emit_parse "$target" "$recreate" "$staging_sha" ""
}

cmd_format_reply() {
  local mode="${MODE:-}"
  local outcome="${OUTCOME:-}"
  local pr_number="${PR_NUMBER:-}"
  local closed_pr="${CLOSED_PR:-}"
  local conflict_issue="${CONFLICT_ISSUE:-}"
  local run_url="${RUN_URL:-}"
  local bot_slug="${BOT_SLUG:-socrates-staging-sync}"
  local reason="${REASON:-}"
  local actor="${ACTOR:-}"

  local run_suffix=""
  if [[ -n "$run_url" ]]; then
    run_suffix=$'\n\n'"執行紀錄：${run_url}"
  fi

  case "$mode" in
    unauthorized)
      printf '@%s 只有具備此 repo `write`（含 `maintain`、`admin`）權限的成員才能觸發 `%s[bot]`。\n' "$actor" "$bot_slug"
      ;;
    help)
      if [[ -n "$reason" ]]; then
        printf '%s\n\n' "$reason"
      fi
      usage_text "$bot_slug"
      ;;
    ambiguous)
      printf '無法從目前頁面判斷要執行哪條流程，請明確指定 `sync` 或 `promote`。\n\n'
      usage_text "$bot_slug"
      ;;
    sync)
      case "$outcome" in
        created)
          printf '已開啟新的 staging 同步 PR：#%s。%s\n' "$pr_number" "$run_suffix"
          ;;
        recreated)
          printf '已關閉舊的同步 PR #%s，重建 `auto/main-into-staging` 並重新開啟 PR #%s。%s\n' "$closed_pr" "$pr_number" "$run_suffix"
          ;;
        updated)
          printf '已更新 staging 同步 PR：#%s。%s\n' "$pr_number" "$run_suffix"
          ;;
        up_to_date)
          printf '`deploy/msi-cubi-staging` 已是最新（已包含 `origin/main`），不需要開同步 PR。%s\n' "$run_suffix"
          ;;
        conflict)
          if [[ -n "$conflict_issue" ]]; then
            printf '`main` 合進 `deploy/msi-cubi-staging` 有衝突，衝突檔案記錄在 issue #%s，請人工解衝突。%s\n' "$conflict_issue" "$run_suffix"
          else
            printf '`main` 合進 `deploy/msi-cubi-staging` 有衝突，請檢查衝突 issue 並人工處理。%s\n' "$run_suffix"
          fi
          ;;
        *)
          printf '執行 staging 同步失敗，請查看執行紀錄。%s\n' "$run_suffix"
          ;;
      esac
      ;;
    promote)
      case "$outcome" in
        created)
          printf '已開啟新的正式環境發布 PR：#%s。%s\n' "$pr_number" "$run_suffix"
          ;;
        recreated)
          printf '已關閉舊的發布 PR #%s，重建 `auto/staging-into-intel` 並重新開啟 PR #%s。%s\n' "$closed_pr" "$pr_number" "$run_suffix"
          ;;
        updated)
          printf '已更新正式環境發布 PR：#%s。%s\n' "$pr_number" "$run_suffix"
          ;;
        up_to_date)
          printf '正式環境 `deploy/msi-cubi-intel` 已含此 staging 版本，不需要發布 PR。%s\n' "$run_suffix"
          ;;
        same_content)
          printf '正式環境與此 staging 版本的檔案內容相同，不需要發布 PR。%s\n' "$run_suffix"
          ;;
        conflict)
          if [[ -n "$conflict_issue" ]]; then
            printf '產生 staging 發布 PR 時遇阻（衝突或 migration 檢查未過），已更新 issue #%s。%s\n' "$conflict_issue" "$run_suffix"
          else
            printf '產生 staging 發布 PR 時遇阻（衝突或 migration 檢查未過），請查看衝突 issue。%s\n' "$run_suffix"
          fi
          ;;
        *)
          printf '執行 staging 發布 PR 失敗，請查看執行紀錄。%s\n' "$run_suffix"
          ;;
      esac
      ;;
    *)
      echo "unknown MODE: $mode" >&2
      return 1
      ;;
  esac
}

subcmd="${1:-}"
case "$subcmd" in
  parse) cmd_parse ;;
  format-reply) cmd_format_reply ;;
  *)
    echo "usage: $0 <parse|format-reply>" >&2
    exit 1
    ;;
esac
