# Security Policy

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Instead, use GitHub's **Private Vulnerability Reporting** (under the repository's **Security** tab -> **Advisories** -> **Report a vulnerability**).

Include a clear description of the issue, steps to reproduce it, and any relevant platform details (OS and pard version).

## Scope Notes

- pard stores the GitHub OAuth token in the operating system's keychain and has no backend server of its own.
- Issues and comments are rendered as sanitized Markdown/HTML inside a Tauri webview with a Content Security Policy enabled.
