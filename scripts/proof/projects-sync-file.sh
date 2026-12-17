#!/usr/bin/env bash
# Proof (docs/api-proof.md, Projects sync file): can one JSON file in a repository keep two
# computers in step? Uses a throwaway branch of kuxyy/pard and deletes it at the end.
set -euo pipefail
REPO="${1:-kuxyy/pard}"
BRANCH="proof/sync-file-$(date +%s)"
FILE="projects.json"
URL="repos/$REPO/contents/$FILE"
body() { printf '{"version":1,"who":"%s"}' "$1" | base64 -w0; }
code() { tr -d '\r' | sed -n 's/^HTTP[^ ]* \([0-9]*\).*/\1/p' | tail -1; }
head_sha=$(gh api "repos/$REPO/git/ref/heads/main" --jq .object.sha)
gh api "repos/$REPO/git/refs" -f ref="refs/heads/$BRANCH" -f sha="$head_sha" --silent
trap 'gh api -X DELETE "repos/$REPO/git/refs/heads/$BRANCH" --silent && echo "branch deleted"' EXIT

echo "missing file: $( (gh api -i "$URL?ref=$BRANCH" 2>/dev/null || true) | code)"
first=$(gh api -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f content="$(body one)" --jq .content.sha)
echo "created, blob $first"
echo "create again with no sha: $( (gh api -i -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f content="$(body two)" 2>/dev/null || true) | code)"
etag=$(gh api -i "$URL?ref=$BRANCH" | tr -d '\r' | sed -n 's/^[Ee][Tt]ag: //p')
used() { gh api rate_limit --jq .resources.core.used; }
before=$(used)
echo "unchanged read: $( (gh api -i "$URL?ref=$BRANCH" -H "If-None-Match: $etag" 2>/dev/null || true) | code), cost $(( $(used) - before ))"
second=$(gh api -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f sha="$first" -f content="$(body two)" --jq .content.sha)
echo "updated with the right sha, blob $second"
echo "read with the old ETag: $( (gh api -i "$URL?ref=$BRANCH" -H "If-None-Match: $etag" 2>/dev/null || true) | code)"
echo "update with the old sha: $( (gh api -i -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f sha="$first" -f content="$(body three)" 2>/dev/null || true) | code)"
gh api "$URL?ref=$BRANCH" --jq '.content' | base64 -d; echo
echo "same content again: $(gh api -i -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f sha="$second" -f content="$(body two)" | code)"
# Two writers at the same instant with the same sha.
for who in left right; do
  ( (gh api -i -X PUT "$URL" -f message=proof -f branch="$BRANCH" -f sha="$second" -f content="$(body $who)" 2>/dev/null || true) | code | sed "s/^/race $who: /") &
done; wait %1 %2 || true
gh api "$URL?ref=$BRANCH" --jq '.content' | base64 -d; echo
