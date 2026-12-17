#!/usr/bin/env bash
# Proof against the real GitHub: GitHub's native Priority issue field, from reading its options to
# setting and clearing a value with a token that has only `repo` access, and whether the issues
# list (free 304 probe, then `since`) notices the change.
#
# Needs a Priority field on the account (Settings > Planning > Issue fields). Writes only to one
# issue it creates in kuxyy/pard, and deletes it at the end even when a step fails.
#
# Not part of the test suite (AGENTS.md > Tests).
# Run: bash scripts/proof/native-priority-field.sh   (uses the token of `gh`)
set -uo pipefail
R=repos/kuxyy/pard
LIST="$R/issues?state=all&per_page=100&sort=updated&direction=desc"
node='' number=''
cleanup() {
  echo "== cleanup"
  [ -n "$node" ] && gh api graphql -f query='mutation($i:ID!){deleteIssue(input:{issueId:$i}){clientMutationId}}' -f i="$node" >/dev/null && echo "issue #$number deleted"
}
trap cleanup EXIT

VALUES='issueFieldValues(first:25){nodes{__typename ... on IssueFieldSingleSelectValue{name optionId field{... on IssueFieldSingleSelect{name}}}}}'
etag() { gh api -i "$LIST" 2>/dev/null | tr -d '\r' | sed -n 's/^[Ee][Tt]ag: //p'; }
seen() { # seen <what> <command...>: one write, then how soon the probe and `since` show it
  local what=$1 tag before t code s; shift
  sleep 4; tag=$(etag); before=$(gh api "$R/issues/$number" --jq .updated_at)
  echo "== $what (updated_at before: $before)"; "$@"
  for t in 1 3 5 8; do
    sleep "$t"; code=$(gh api -i -H "If-None-Match: $tag" "$LIST" 2>/dev/null | head -1 | cut -d' ' -f2)
    s=$(gh api "$LIST&since=$before" --jq "[.[]|select(.number==$number)|\"\(.updated_at) \([.issue_field_values[]?|\"\(.issue_field_name // .name)=\(.single_select_option.name // .value)\"])\"]|join(\" \")")
    echo "after +${t}s: probe $code, since: $s"
  done
}

echo "== definitions"
gh api graphql -f query='{repository(owner:"kuxyy",name:"pard"){issueFields(first:25){nodes{... on IssueFieldCommon{name dataType visibility} ... on IssueFieldSingleSelect{id options{id name color}}}}}}' --jq '.data.repository.issueFields.nodes[]'
read -r field urgent low <<<"$(gh api graphql -f query='{repository(owner:"kuxyy",name:"pard"){issueFields(first:25){nodes{... on IssueFieldSingleSelect{id name options{id name}}}}}}' --jq '.data.repository.issueFields.nodes[]|select(.name=="Priority")|"\(.id) \(.options[]|select(.name=="Urgent").id) \(.options[]|select(.name=="Low").id)"')"
[ -n "${low:-}" ] || { echo "no Priority field with Urgent and Low"; exit 1; }

echo "== create with priority and status in one call"
repo=$(gh api graphql -f query='{repository(owner:"kuxyy",name:"pard"){id}}' --jq .data.repository.id)
out=$(gh api graphql -f query="mutation(\$r:ID!,\$f:ID!,\$o:ID!,\$s:ID!){createIssue(input:{repositoryId:\$r,title:\"[pard proof] native priority\",statusId:\$s,issueFields:[{fieldId:\$f,singleSelectOptionId:\$o}]}){issue{id number status{name} $VALUES}}}" -f r="$repo" -f f="$field" -f o="$low" -f s=IS_kgAD) || { echo "$out"; exit 1; }
echo "$out"
node=$(sed -E 's/.*"issue":\{"id":"([^"]+)".*/\1/' <<<"$out"); number=$(sed -E 's/.*"number":([0-9]+).*/\1/' <<<"$out")

setp() { gh api graphql -f query="mutation(\$i:ID!,\$f:ID!,\$o:ID!){setIssueFieldValue(input:{issueId:\$i,issueFields:[{fieldId:\$f,singleSelectOptionId:\$o}]}){issue{updatedAt $VALUES}}}" -f i="$node" -f f="$field" -f o="$1"; echo; }
clearp() { gh api graphql -f query="mutation(\$i:ID!,\$f:ID!){setIssueFieldValue(input:{issueId:\$i,issueFields:[{fieldId:\$f,delete:true}]}){issue{updatedAt $VALUES}}}" -f i="$node" -f f="$field"; echo; }
seen "set Urgent" setp "$urgent"
echo "== REST shape"; gh api "$R/issues/$number" --jq .issue_field_values
seen "clear" clearp

echo "== cost of reading 100 issues with everything"
gh api graphql -f query="{rateLimit{cost} repository(owner:\"kuxyy\",name:\"pard\"){issues(first:100){nodes{number status{name} milestone{title} labels(first:20){nodes{name}} $VALUES}}}}" --jq .data.rateLimit.cost
