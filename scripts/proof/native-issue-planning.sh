#!/usr/bin/env bash
# Proof against the real GitHub: can an issue carry its own planning, without a Project?
# Covers the native status, labels, a milestone as a cycle, and issue fields for priority, and
# checks that the issues list (free 304 probe, then `since`) notices each change.
#
# Writes only to one issue, one milestone and two labels that it creates in kuxyy/pard, all named
# "[pard proof]" or "pard-proof:", and deletes them at the end even when a step fails. It never
# closes an issue and never sets Done.
#
# Not part of the test suite (AGENTS.md > Tests).
# Run: bash scripts/proof/native-issue-planning.sh   (uses the token of `gh`)
set -uo pipefail
R=repos/kuxyy/pard
LIST="$R/issues?state=all&per_page=100&sort=updated&direction=desc"
node='' number='' milestone=''

cleanup() {
  echo "== cleanup"
  [ -n "$node" ] && gh api graphql -f query='mutation($i:ID!){deleteIssue(input:{issueId:$i}){clientMutationId}}' -f i="$node" >/dev/null && echo "issue #$number deleted"
  [ -n "$milestone" ] && gh api -X DELETE "$R/milestones/$milestone" && echo "milestone deleted"
  for l in pard-proof:area pard-proof:high; do gh api -X DELETE "$R/labels/$l" && echo "label $l deleted"; done
}
trap cleanup EXIT

etag() { gh api -i "$LIST" 2>/dev/null | tr -d '\r' | sed -n 's/^[Ee][Tt]ag: //p'; }
used() { gh api rate_limit --jq '"core \(.resources.core.used) graphql \(.resources.graphql.used)"'; }
issue() { gh api "$R/issues/$number" --jq '"\(.updated_at) status=\(.status.name) labels=\([.labels[].name]|join(",")) milestone=\(.milestone.title) due=\(.milestone.due_on)"'; }
# seen <what> <command...>: runs one write and says whether the cheap probe notices it.
seen() {
  local what=$1 tag before code i; shift
  sleep 3; tag=$(etag); before=$(gh api "$R/issues/$number" --jq .updated_at)
  echo "== $what"; "$@" || { echo "write failed"; return; }
  for i in 2 3 5; do
    sleep "$i"; code=$(gh api -i -H "If-None-Match: $tag" "$LIST" 2>/dev/null | head -1 | cut -d' ' -f2)
    [ "$code" = 200 ] && break
  done
  echo "probe: $code; updated_at before: $before"; issue
}

echo "== setup"; used
gh api "$R/labels" -f name=pard-proof:area -f color=cccccc --jq .name
gh api "$R/labels" -f name=pard-proof:high -f color=cc0000 --jq .name
milestone=$(gh api "$R/milestones" -f title='[pard proof] cycle' -f due_on=2026-12-31T12:00:00Z --jq .number); echo "milestone $milestone"

echo "== create with no status, as an agent would"
out=$(gh api "$R/issues" -f title='[pard proof] native planning' -f 'labels[]=pard-proof:area' --jq '"\(.node_id) \(.number) \(.status.name)"') || exit 1
read -r node number status <<<"$out"; echo "#$number born in: $status"

setstatus() { gh api graphql -f query='mutation($i:ID!,$s:ID!){setIssueStatus(input:{issueId:$i,statusId:$s}){issue{updatedAt status{name} labels(first:20){nodes{name}} milestone{title}}}}' -f i="$node" -f s="$1" --jq .data.setIssueStatus.issue; }
seen "status to Todo (GraphQL)" setstatus IS_kgAD
seen "priority as a label" gh api "$R/issues/$number/labels" -f 'labels[]=pard-proof:high' --jq '[.[].name]'
seen "cycle as a milestone" gh api -X PATCH "$R/issues/$number" -F milestone="$milestone" --jq .milestone.title
seen "milestone date moved (the issue itself is not edited)" gh api -X PATCH "$R/milestones/$milestone" -f due_on=2027-01-15T12:00:00Z --jq .due_on

echo "== filters on the server"
gh api "$R/issues?labels=pard-proof:area&state=all" --jq '"by label: \([.[].number])"'
gh api "$R/issues?milestone=$milestone&state=all" --jq '"by milestone: \([.[].number])"'

echo "== everything in one GraphQL read"
gh api graphql -f query='{rateLimit{cost} repository(owner:"kuxyy",name:"pard"){issues(first:100){nodes{number status{id name} milestone{title dueOn} labels(first:20){nodes{name}} issueFieldValues(first:25){nodes{__typename}}}}}}' --jq '"cost \(.data.rateLimit.cost), \(.data.repository.issues.nodes|length) issues"'

echo "== issue fields (priority)"
gh api graphql -f query='{repository(owner:"kuxyy",name:"pard"){viewerCanSeeIssueFields issueFields(first:25){totalCount} pinnedIssueFields(first:10){totalCount}}}' --jq .data.repository
gh api user/issue-fields --jq length 2>&1 | tail -1
used
