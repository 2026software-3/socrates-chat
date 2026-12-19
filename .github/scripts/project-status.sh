#!/usr/bin/env bash
# Env: GH_TOKEN (needs org Projects read/write), REPO (owner/name), ORG, PROJECT_NUMBER,
#      MODE (event|sweep|assigned|pr), DRY_RUN (true|false),
#      ISSUE (event, assigned), PR / PR_ACTION / PR_DRAFT / PR_MERGED (pr),
#      READ_TOKEN (pr: optional token that can read pull requests, defaults to GH_TOKEN),
#      RETRY_DELAY (seconds, default 2; multiplied by the attempt number between retries)
set -euo pipefail

: "${GH_TOKEN:?PROJECT_TOKEN secret is not set; GITHUB_TOKEN cannot write org Projects (see CONTRIBUTING.md)}"
: "${REPO:?}" "${ORG:?}" "${PROJECT_NUMBER:?}" "${MODE:?}"
DRY_RUN="${DRY_RUN:-false}"
OWNER="${REPO%%/*}"
NAME="${REPO##*/}"

RETRY_DELAY="${RETRY_DELAY:-2}"
FAILED=()

fail() { echo "::error::$*" >&2; FAILED+=("$*"); }

# "json" also requires an object body with data and without errors (gh exits 0 on some GraphQL errors).
retry() {
  local kind="$1" attempt out err
  shift
  local call_summary="${*:2:2}"
  err=$(mktemp)
  for attempt in 1 2 3 4; do
    if out=$("$@" 2>"$err") &&
      { [[ "$kind" != json ]] || jq -e 'type == "object" and (has("errors") | not) and (.data != null)' >/dev/null 2>&1 <<<"$out"; }; then
      rm -f "$err"
      printf '%s' "$out"
      return 0
    fi
    echo "attempt $attempt/4 failed ($call_summary): $(head -c 300 "$err") $(head -c 300 <<<"${out:-}")" >&2
    if (( attempt < 4 )); then sleep $(( RETRY_DELAY * attempt )); fi
  done
  rm -f "$err"
  return 1
}

meta=$(retry json gh api graphql -f org="$ORG" -F num="$PROJECT_NUMBER" -f query='
  query($org: String!, $num: Int!) {
    organization(login: $org) {
      projectV2(number: $num) {
        id
        field(name: "Status") { ... on ProjectV2SingleSelectField { id options { id name } } }
      }
    }
  }') || { echo "::error::could not read the Project (check PROJECT_TOKEN and PROJECT_NUMBER)" >&2; exit 1; }
PROJECT_ID=$(jq -r '.data.organization.projectV2.id' <<<"$meta")
FIELD_ID=$(jq -r '.data.organization.projectV2.field.id' <<<"$meta")
option_id() {
  local status_name="$1"
  jq -er --arg n "$status_name" '.data.organization.projectV2.field.options[] | select(.name == $n) | .id' <<<"$meta"
}
READY_ID=$(option_id Ready)
BACKLOG_ID=$(option_id Backlog)
INPROGRESS_ID=$(option_id "In progress")
INREVIEW_ID=$(option_id "In review")

set_status() {
  local item_id="$1" status_option_id="$2"
  retry json gh api graphql -f project="$PROJECT_ID" -f item="$item_id" -f field="$FIELD_ID" -f opt="$status_option_id" -f query='
    mutation($project: ID!, $item: ID!, $field: ID!, $opt: String!) {
      updateProjectV2ItemFieldValue(input: {projectId: $project, itemId: $item, fieldId: $field,
        value: {singleSelectOptionId: $opt}}) { projectV2Item { id } }
    }' >/dev/null
}

load_issue() {
  local issue="$1" info state type
  info=$(retry json gh api graphql -f owner="$OWNER" -f name="$NAME" -F n="$issue" -f query='
    query($owner: String!, $name: String!, $n: Int!) {
      repository(owner: $owner, name: $name) {
        issue(number: $n) {
          state
          issueType { name }
          projectItems(first: 20) {
            nodes {
              id
              project { id }
              fieldValueByName(name: "Status") { ... on ProjectV2ItemFieldSingleSelectValue { name } }
            }
          }
        }
      }
    }') || { fail "#$issue: could not read the issue"; return 1; }
  state=$(jq -r '.data.repository.issue.state' <<<"$info")
  type=$(jq -r '.data.repository.issue.issueType.name // ""' <<<"$info")
  ISSUE_ITEM=$(jq -r --arg p "$PROJECT_ID" '[.data.repository.issue.projectItems.nodes[] | select(.project.id == $p)][0].id // ""' <<<"$info")
  ISSUE_STATUS=$(jq -r --arg p "$PROJECT_ID" '[.data.repository.issue.projectItems.nodes[] | select(.project.id == $p)][0].fieldValueByName.name // ""' <<<"$info")
  [[ "$state" == OPEN && "$type" == Task && -n "$ISSUE_ITEM" ]]
}

move() {
  local issue="$1" to_status="$2" to_option_id="$3" from
  shift 3
  local from_statuses=("$@")
  for from in "${from_statuses[@]}"; do
    if [[ "$ISSUE_STATUS" == "$from" ]]; then
      echo "#$issue: $ISSUE_STATUS -> $to_status"
      [[ "$DRY_RUN" == true ]] || set_status "$ISSUE_ITEM" "$to_option_id" || fail "#$issue: could not set Status to $to_status"
      return 0
    fi
  done
}

reconcile() {
  local issue="$1" open_blockers
  load_issue "$issue" || return 0
  [[ "$ISSUE_STATUS" == Backlog || "$ISSUE_STATUS" == Ready ]] || return 0
  open_blockers=$(retry text gh api "repos/$REPO/issues/$issue/dependencies/blocked_by" --paginate --jq '.[] | select(.state == "open") | .number') ||
    { fail "#$issue: could not read blocked-by"; return 0; }
  if [[ -z "$open_blockers" ]]; then
    move "$issue" Ready "$READY_ID" Backlog
  else
    move "$issue" Backlog "$BACKLOG_ID" Ready
  fi
}

case "$MODE" in
  event)
    : "${ISSUE:?}"
    nums=$(retry text gh api "repos/$REPO/issues/$ISSUE/dependencies/blocking" --paginate --jq '.[].number') ||
      { echo "::error::could not list the issues blocked by #$ISSUE" >&2; exit 1; }
    for n in $nums; do
      reconcile "$n"
    done
    ;;
  sweep)
    nums=$(retry text gh api "repos/$REPO/issues?state=open&per_page=100" --paginate --jq '.[] | select(.pull_request | not) | .number') ||
      { echo "::error::could not list open issues" >&2; exit 1; }
    for n in $nums; do
      reconcile "$n"
    done
    ;;
  assigned)
    : "${ISSUE:?}"
    if load_issue "$ISSUE"; then move "$ISSUE" "In progress" "$INPROGRESS_ID" Backlog Ready; fi
    ;;
  pr)
    : "${PR:?}" "${PR_ACTION:?}"
    case "$PR_ACTION" in
      opened | reopened | ready_for_review)
        [[ "${PR_DRAFT:-false}" == true ]] && exit 0
        to="In review"; opt="$INREVIEW_ID"; from=(Backlog Ready "In progress")
        ;;
      converted_to_draft | closed)
        [[ "$PR_ACTION" == closed && "${PR_MERGED:-false}" == true ]] && exit 0 # merged: built-in workflow sets Done
        to="In progress"; opt="$INPROGRESS_ID"; from=("In review")
        ;;
      *) exit 0 ;;
    esac
    nums=$(GH_TOKEN="${READ_TOKEN:-$GH_TOKEN}" retry json gh api graphql -f owner="$OWNER" -f name="$NAME" -F pr="$PR" -f query='
      query($owner: String!, $name: String!, $pr: Int!) {
        repository(owner: $owner, name: $name) {
          pullRequest(number: $pr) { closingIssuesReferences(first: 50) { nodes { number } } }
        }
      }' | jq -r '.data.repository.pullRequest.closingIssuesReferences.nodes[].number') ||
      { echo "::error::could not read the issues closed by PR #$PR" >&2; exit 1; }
    for n in $nums; do
      if load_issue "$n"; then move "$n" "$to" "$opt" "${from[@]}"; fi
    done
    ;;
  *) echo "unknown MODE: $MODE" >&2; exit 1 ;;
esac

if (( ${#FAILED[@]} )); then
  echo "${#FAILED[@]} step(s) failed:" >&2
  printf ' - %s\n' "${FAILED[@]}" >&2
  exit 1
fi
