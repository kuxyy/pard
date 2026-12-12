#!/usr/bin/env bash
# Proof against the real GitHub (not part of the suite): does a conditional request to a full
# page of the REST Project items list notice an item added on a new page? Adds an issue to the
# test Project, checks, then removes the item.
#
# Usage: bash scripts/proof/project-items-paging.sh
# Needs: gh signed in with the `project` scope; the test Project holding exactly 2 items.
set -euo pipefail

PROJECT_ID=${PARD_TEST_PROJECT_ID:?set PARD_TEST_PROJECT_ID}
NEW_CONTENT=${PARD_TEST_CONTENT_ID:?set PARD_TEST_CONTENT_ID}
USER_LOGIN=${USER_LOGIN:-kuxyy}
PROJECT_NUMBER=${PROJECT_NUMBER:-1}
STATUS_FIELD_REST_ID=${PARD_TEST_STATUS_FIELD_REST_ID:?set PARD_TEST_STATUS_FIELD_REST_ID}
PAGE="users/$USER_LOGIN/projectsV2/$PROJECT_NUMBER/items?per_page=2&fields[]=$STATUS_FIELD_REST_ID"   # a full page

etag() { gh api -i "$1" | grep -i '^etag:' | sed 's/^[^:]*: //' | tr -d '\r'; }

BEFORE=$(etag "$PAGE")
echo "Order of the list: $(gh api "$PAGE" --jq '[.[].id]') (ascending item id)"
ITEM=$(gh api graphql -f query="mutation { addProjectV2ItemById(input: {projectId: \"$PROJECT_ID\", contentId: \"$NEW_CONTENT\"}) { item { id } } }" --jq '.data.addProjectV2ItemById.item.id')
sleep 5
echo "Full page 1 with its old ETag after the add: $(gh api -i -H "If-None-Match: $BEFORE" "$PAGE" 2>/dev/null | head -1 | tr -d '\r' || true)"
echo "Page 1 now links to a next page: $(gh api -i "$PAGE" | grep -qi '^link:.*rel="next"' && echo yes || echo no)"
gh api graphql -f query="mutation { deleteProjectV2Item(input: {projectId: \"$PROJECT_ID\", itemId: \"$ITEM\"}) { deletedItemId } }" >/dev/null
sleep 5
echo "Item removed; page 1 ETag back to the original: $([ "$(etag "$PAGE")" = "$BEFORE" ] && echo yes || echo no)"
