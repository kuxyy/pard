#!/usr/bin/env bash
# Proof against the real GitHub (not part of the suite): what does a change made only to a
# Project field look like to each way of reading a Project? Changes the Status of one item of
# the test Project, checks, then puts the original value back.
#
# Usage: bash scripts/proof/project-field-change.sh
# Needs: gh signed in with the `project` scope.
set -euo pipefail

USER_LOGIN=${USER_LOGIN:-kuxyy}
PROJECT_NUMBER=${PROJECT_NUMBER:-1}
PROJECT_ID=${PARD_TEST_PROJECT_ID:?set PARD_TEST_PROJECT_ID}
# Pick an item and an issue untouched today, or the day filter check proves nothing.
ITEM_ID=${PARD_TEST_ITEM_ID:?set PARD_TEST_ITEM_ID}
ISSUE=${ISSUE:-kuxyy/pard/issues/1}
STATUS_FIELD=${PARD_TEST_STATUS_FIELD:?set PARD_TEST_STATUS_FIELD}
STATUS_FIELD_REST_ID=${PARD_TEST_STATUS_FIELD_REST_ID:?set PARD_TEST_STATUS_FIELD_REST_ID}
# Status options: Todo f75ad846, In Progress 47fc9ee4. Never Done: the Project's built-in
# workflow closes the issue when Status becomes Done, which also moves the issue's date (seen on
# 2026-12-10; the issue had to be reopened).
ORIGINAL=${ORIGINAL:-47fc9ee4}   # issue #1 is In Progress
OTHER=${OTHER:-f75ad846}
TODAY=$(date -u +%F)
ITEMS="users/$USER_LOGIN/projectsV2/$PROJECT_NUMBER/items?per_page=100&fields[]=$STATUS_FIELD_REST_ID"

etag() { gh api -i "$ITEMS" | grep -i '^etag:' | sed 's/^[Ee][Tt][Aa][Gg]: //' | tr -d '\r'; }
conditional() { gh api -i -H "If-None-Match: $1" "$ITEMS" 2>/dev/null | head -1 | tr -d '\r' || true; }
set_status() {
  gh api graphql -f query="mutation { updateProjectV2ItemFieldValue(input: {projectId: \"$PROJECT_ID\", itemId: \"$ITEM_ID\", fieldId: \"$STATUS_FIELD\", value: {singleSelectOptionId: \"$1\"}}) { projectV2Item { id } } }" --jq '.data.updateProjectV2ItemFieldValue.projectV2Item.id' >/dev/null
}
snapshot() {
  echo "  project updatedAt: $(gh api graphql -f query="query { node(id: \"$PROJECT_ID\") { ... on ProjectV2 { updatedAt } } }" --jq '.data.node.updatedAt')"
  echo "  item updated_at:   $(gh api "$ITEMS" --jq ".[] | select(.node_id == \"$ITEM_ID\") | .updated_at")"
  echo "  issue updated_at:  $(gh api "repos/$ISSUE" --jq '.updated_at + " (" + .state + ")"')"
  echo "  GraphQL updated:>=$TODAY returns the item: $(gh api graphql -f query="query { node(id: \"$PROJECT_ID\") { ... on ProjectV2 { items(first: 100, query: \"updated:>=$TODAY\") { nodes { id } } } } }" --jq "[.data.node.items.nodes[].id] | index(\"$ITEM_ID\") != null")"
  echo "  REST q=updated:>=$TODAY returns the item: $(gh api "$ITEMS&q=updated:>=$TODAY" --jq "[.[].node_id] | index(\"$ITEM_ID\") != null")"
}

echo "Before (original Status):"
snapshot
BEFORE=$(etag)

set_status "$OTHER"
sleep 5
echo "After changing Status:"
echo "  REST items with the old ETag: $(conditional "$BEFORE")"
snapshot
AFTER=$(etag)

set_status "$ORIGINAL"
sleep 5
echo "After putting the original Status back:"
echo "  REST items with the ETag from the changed state: $(conditional "$AFTER")"
echo "  Same ETag as before the change: $([ "$(etag)" = "$BEFORE" ] && echo yes || echo no)"
