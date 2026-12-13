#!/usr/bin/env sh
# Blocks secrets/tokens and private .env/key files from entering commits or the repository.
# Usage:
#   sh scripts/check-secrets.sh --staged
#   sh scripts/check-secrets.sh --commit-msg <file>
#   sh scripts/check-secrets.sh --ci <base-ref>
#   sh scripts/check-secrets.sh --self-test

set -eu

# Regex for real tokens / secrets (never prints matched secret text).
# - GitHub OAuth / PAT / App / Refresh tokens (real ones are 36+ chars; >=20 skips short test stubs)
# - GitHub fine-grained PATs
# - PEM private key headers
# - Common API keys (OpenAI/Anthropic sk-..., AWS AKIA...)
# - Literal PARD_TOKEN / PARD_OAUTH_TOKEN / PARD_GH_TOKEN / GITHUB_TOKEN / GH_TOKEN assignments
#   (16+ literal non-placeholder characters, not starting with $ or <)
SECRET_ERE='(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|sk-(ant-|proj-)?[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|(PARD_TOKEN|PARD_OAUTH_TOKEN|PARD_GH_TOKEN|GITHUB_TOKEN|GH_TOKEN)=\\?[A-Za-z0-9_./+:-]{16,})'

is_blocked_path() {
    p="$1"
    base=$(basename "$p")
    lower=$(printf '%s' "$base" | tr '[:upper:]' '[:lower:]')
    case "$lower" in
        .env.example|.env.sample|.env.template)
            return 1
            ;;
        .env|.env.*|*.pem|*.key|*.p12|*.pfx|id_rsa|id_ed25519)
            return 0
            ;;
        *)
            return 1
            ;;
    esac
}

scan_text_for_secrets() {
    label="$1"
    # Read stdin; report only line numbers, never print matched secret values.
    hits=$(grep -nE "$SECRET_ERE" | cut -d: -f1 | tr '\n' ',' | sed 's/,$//' || true)
    if [ -n "$hits" ]; then
        printf 'ERROR: potential token or secret detected in %s (line(s): %s)\n' "$label" "$hits" >&2
        return 1
    fi
    return 0
}

check_staged() {
    failed=0
    # 1. Check staged file paths for private .env / key files.
    for path in $(git diff --cached --name-only --diff-filter=AMR); do
        if is_blocked_path "$path"; then
            printf 'ERROR: blocked private env/key file staged for commit: %s\n' "$path" >&2
            failed=1
        fi
    done

    # 2. Check added lines in staged diff (excluding deleted lines and diff headers).
    for path in $(git diff --cached --name-only --diff-filter=AM); do
        # Skip binary files.
        added=$(git diff --cached -U0 -- "$path" | grep -E '^\+[^+]' | sed 's/^+//' || true)
        if [ -n "$added" ]; then
            if ! printf '%s\n' "$added" | scan_text_for_secrets "staged changes in $path"; then
                failed=1
            fi
        fi
    done

    if [ "$failed" -ne 0 ]; then
        printf 'Commit blocked by scripts/check-secrets.sh. Remove the secret or private .env file and try again.\n' >&2
        return 1
    fi
    return 0
}

check_commit_msg() {
    msg_file="$1"
    if [ ! -f "$msg_file" ]; then
        printf 'ERROR: commit message file not found: %s\n' "$msg_file" >&2
        return 1
    fi
    # Strip git comment lines starting with '#'.
    body=$(grep -v '^#' "$msg_file" || true)
    if [ -n "$body" ]; then
        if ! printf '%s\n' "$body" | scan_text_for_secrets "commit message"; then
            printf 'Commit blocked by scripts/check-secrets.sh. Never include tokens or secrets in commit messages.\n' >&2
            return 1
        fi
    fi
    return 0
}

check_ci() {
    base_ref="$1"
    failed=0

    # 1. Check all tracked files for private .env / key paths.
    for path in $(git ls-files); do
        if is_blocked_path "$path"; then
            printf 'ERROR: blocked private env/key file tracked in repository: %s\n' "$path" >&2
            failed=1
        fi
    done

    # 2. Scan all tracked non-binary files for embedded secrets in one fast git grep pass.
    # Print only file:line (never matched secret values).
    tree_hits=$(git grep -nI -E "$SECRET_ERE" | cut -d: -f1,2 || true)
    if [ -n "$tree_hits" ]; then
        printf 'ERROR: potential token or secret in tracked files:\n%s\n' "$tree_hits" >&2
        failed=1
    fi

    # 3. Check commit messages in <base_ref>..HEAD.
    for sha in $(git rev-list "${base_ref}..HEAD"); do
        msg=$(git show -s --format=%B "$sha")
        if ! printf '%s\n' "$msg" | scan_text_for_secrets "commit message $sha"; then
            failed=1
        fi
    done

    if [ "$failed" -ne 0 ]; then
        printf 'Secret/env check failed (scripts/check-secrets.sh).\n' >&2
        return 1
    fi
    printf 'Secret/env check passed.\n'
    return 0
}

run_self_test() {
    # Construct synthetic secret strings via concatenation so this script itself stays clean.
    fake_gho="gho_""1234567890abcdefghijklmnop"
    fake_pat="github_pat_""1234567890abcdefghijklmnop"
    fake_env_assign="PARD_TOKEN=""abcdefghijklmnop1234"
    fake_pem="-----BEGIN ""PRIVATE KEY-----"

    # Must REJECT real-looking tokens and private env paths.
    if printf 'Verified: PARD_TOKEN=\\%s\n' "$fake_gho" | scan_text_for_secrets "test-gho" 2>/dev/null; then
        printf 'SELF-TEST FAILED: fake gho token was not blocked\n' >&2
        return 1
    fi
    if printf 'token=%s\n' "$fake_pat" | scan_text_for_secrets "test-pat" 2>/dev/null; then
        printf 'SELF-TEST FAILED: fake github_pat token was not blocked\n' >&2
        return 1
    fi
    if printf '%s cargo run\n' "$fake_env_assign" | scan_text_for_secrets "test-assign" 2>/dev/null; then
        printf 'SELF-TEST FAILED: literal PARD_TOKEN assignment was not blocked\n' >&2
        return 1
    fi
    if printf '%s\n' "$fake_pem" | scan_text_for_secrets "test-pem" 2>/dev/null; then
        printf 'SELF-TEST FAILED: private key header was not blocked\n' >&2
        return 1
    fi
    for bad_path in ".env" "ui/.env.local" "secrets/.env.production" "cert.pem" "private.key"; do
        if ! is_blocked_path "$bad_path"; then
            printf 'SELF-TEST FAILED: blocked path was allowed: %s\n' "$bad_path" >&2
            return 1
        fi
    done

    # Must ALLOW templates, env var references, and short test stubs.
    for ok_path in ".env.example" "ui/.env.sample" ".env.template" "crates/engine/src/lib.rs"; do
        if is_blocked_path "$ok_path"; then
            printf 'SELF-TEST FAILED: allowed path was blocked: %s\n' "$ok_path" >&2
            return 1
        fi
    done
    if ! printf 'PARD_TOKEN=$PARD_TOKEN gho_test Ov23li0QCnpgVjhznQ5p\n' | scan_text_for_secrets "test-safe"; then
        printf 'SELF-TEST FAILED: safe reference was falsely blocked\n' >&2
        return 1
    fi

    printf 'scripts/check-secrets.sh self-test passed.\n'
    return 0
}

case "${1:-}" in
    --staged)
        check_staged
        ;;
    --commit-msg)
        check_commit_msg "${2:-}"
        ;;
    --ci)
        check_ci "${2:-origin/main}"
        ;;
    --self-test)
        run_self_test
        ;;
    *)
        printf 'Usage: %s (--staged | --commit-msg <file> | --ci <base-ref> | --self-test)\n' "$0" >&2
        exit 2
        ;;
esac
