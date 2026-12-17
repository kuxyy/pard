# PRD: pard

What the product is and does, who it is for and what is left out. How it is built is in [architecture.md](architecture.md), the delivery order in the [roadmap](roadmap/README.md), and the reason behind each choice in [adr/](adr/README.md).

Name: `pard`, for now, with the header "less noise. more progress." The subheader is "Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents." The logo and the app icon, alpha, are in `assets/brand/`. The repository is `kuxyy/pard`.

## Problem

Linear has the best issue-tracking experience, but its free plan stops at 250 issues and the paid plan costs US$ 10 to 12 per month, forever. GitHub Issues + Projects is free, unlimited, already linked to PRs and has an official MCP server, but its interface is slow and unpleasant. The existing clients (Gitsu, githq) charge for the parts that matter or fall short on polish.

On top of that, developers who work with coding agents spend the day following what the agents produce: open PRs, failed checks, Actions runs, versions to publish, decision documents. On GitHub this is spread across tabs, repositories and notification emails. No tool brings it together.

## Goal

A desktop client for the whole GitHub work cycle (Issues, Projects, Pull Requests, Actions, Releases and documents). Fast, good-looking and keyboard-first, for a solo developer who works with agents. Runs on Windows, macOS and Linux.

Pard Dark is the default theme, with more built-in themes and custom themes ([ADR-0009](adr/0009-visual-identity-and-themes.md)).

At any moment, the app answers two questions: **what is left to do** (issues and Projects) and **what needs my attention now** (a PR to review, a failed check, a stuck run, a pending release).

GitHub is the whole backend. The app has no server of its own.

## User

A solo developer who owns the repositories, delegates much of the coding to agents (Claude Code, Codex) and uses the app to plan, follow and close their work. Lives on the keyboard.

## Principles

1. **GitHub is the source of truth for what it stores.** The local cache can be deleted and rebuilt at any time.
2. **Every read comes from local disk.** The UI never waits on the network to show something.
3. **Every write is optimistic.** The UI changes immediately; GitHub's response confirms or rolls back, with no re-fetch ([ADR-0005](adr/0005-optimistic-writes-without-refetch.md)).
4. **Everything by keyboard.** No action requires a mouse.
5. **The rate limit is a budget.** The app runs all day well below GitHub's 5,000 per hour, leaving room for the agents that use the same account ([ADR-0004](adr/0004-rate-limit-budget.md)).
6. **What only the app knows stays apart.** Snooze, mute, drafts, themes and preferences live in a local state store separate from the cache, because GitHub doesn't store them ([ADR-0003](adr/0003-sqlite-cache-and-local-state.md)).

## Out of the first version

- Multiple users, permissions and real-time collaboration.
- Mobile and web versions.
- Roadmap, timeline and charts.
- AI features inside the app.
- An MCP server of its own (agents use GitHub's official MCP server).
- Line-by-line code review (diff with inline comments). The app shows the changed files and opens the diff in the browser or the editor.
- Editing workflow files and configuring runners.
- Webhooks: with no server, everything arrives by polling.

## From Linear to GitHub

For people coming from Linear: where each concept lives on GitHub. A Linear team splits in two: the repository gives numbering, labels and permissions, and the Project holds the workflow (status, priority, estimate and cycle) for one or many repositories ([ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md)). In pard the Project is also the scope of navigation, in two layers: account → Project.

| Linear concept | On GitHub |
|---|---|
| Workspace | Account or organization |
| Team | Repository (numbering, labels) and Project (workflow) |
| Project | Project (v2) |
| Issue `DEV-123` | Issue `#123` of the repository |
| Status | Project `Status` field (single select), options mapped by pard |
| Priority | A Project single-select field, found by pard or chosen by the user |
| Estimate | Project number field |
| Cycle | Project iteration field |
| Sub-issue | Native sub-issue |
| Label | Label |
| Milestone | Milestone |
| Blocks / blocked by | Native issue dependency |
| Linked PR | `Closes #123` in the PR |
| Inbox | GitHub notifications |
| CI integration | Checks and Actions runs |
| Release / changelog | GitHub release |
| Documents | Markdown files in the repository ([ADR-0007](adr/0007-documents-as-markdown-in-repo.md)) |

## Screens

1. **Issue list.** Inside a Project: its items plus every issue, open or closed, of its linked repositories that you chose in Sources (a linked repository not chosen shows only its items). Grouped by status, filtered by repository, label, priority, cycle and text. When an issue belongs to several Projects, the open Project supplies its workflow throughout the list, board and detail. The start screen.
2. **Board.** The same issues in columns by status, moved by keyboard or by drag.
3. **Issue detail.** Title, description in the rich editor, fields on the side, sub-issues, linked PRs with their check status, and comments.
4. **Command palette** (`Ctrl+K`). Every action in the app is reachable from it.
5. **Create issue** (`C`). A quick modal with title, description and fields.
6. **All issues.** One list with the issues of every chosen Project.
7. **Inbox.** GitHub notifications and the app's own alerts in one GitHub-style columned list (unread dot, selection checkbox, subject icon, repo/title, reason, avatars, relative time): a PR asking for your review, a review received, a failed check on your PR, a run that failed or got stuck, a mention, a draft release. Mark as done (syncing `DELETE /notifications/threads/{id}` to GitHub, individually or in bulk), mark as read, snooze, mute the thread and open the item, all by keyboard.
8. **PR list.** Two-pane Reviews layout (list on the left, detail on the right). Open PR groups (`Ready to merge` first, then draft, waiting for review, changes requested, approved, failing checks) are expanded by default; `Merged` and `Closed` groups are collapsed by default. Filter by author (you, agents, others), repository and label. Active check icons animate continuously.
9. **PR detail.** Top bar with diff stats (`+N -M`), `Overview` and `Files` tabs, metadata strip (Status with purple `Merged` and red `Closed`, Reviewers with `+ Add reviewer` searchable picker, Checks with searchable popover showing groups, durations and re-run failing, Branch), `Resolves` card for closing issues, Markdown description, checks with the failed step, changed files with line counts, comments and timeline. Actions: comment, approve, request changes, request reviewer, mark ready, convert to draft, re-run failed checks, merge (with the repository's default method) and delete the branch.
10. **Actions.** Filtered runs list (`Workflow`, `Event`, `Status`, `Branch`, `Actor`) with animated active icons, PR-matched subtitles, branch pills, timestamps and durations. Opening a run switches to a two-pane view: jobs on the left, and the selected job's bordered steps card with durations and expandable failed-step log tail on the right. Actions: re-run (all or only the failed jobs), cancel and trigger a workflow with `workflow_dispatch`, filling in its inputs.
11. **Releases.** Releases and tags per repository, with what went in since the last one (PRs and closed issues). Actions: create a draft from a tag or a milestone, generate notes with GitHub, edit and publish.
12. **Documents.** The tree of Markdown files in a chosen folder of each repository (default `docs/`). Opens straight into the rich editor: the Markdown is rendered and edited in place, with headings, lists, tables, code, links and issue mentions (`#123`). The draft is saved to disk on every keystroke; sending it to GitHub makes a commit. Full-text search across all documents.
13. **Settings.** Sign-in, chosen repositories and Projects, theme (pick, create, duplicate, edit, import), UI font and mono font, sync status and rate-limit usage.

Inside a Project, a tab row under the title holds **Overview**, **Issues** (where a Project opens) and one tab per GitHub view, in GitHub's order:

- **Overview.** The Project's short description, linked repositories, "Open on GitHub" and its `readme`, rendered as Markdown and edited in a text box; the change shows at once, and a refused save shows GitHub's reason. An empty `readme` says the Project has no overview yet.
- **A view.** The Project's issues through that view: a board view as the board, a table or roadmap view as the list. pard applies free text, `is:open`/`closed`/`issue`/`pr`, `label:`, `assignee:` (with `@me`), `no:assignee`/`label`, `repo:`, the status, priority and cycle fields (`@current`, `@next`, `@previous`), comma lists and `-` to exclude. What it does not apply, including sorting or grouping other than by status, is named in a quiet line above the issues. The list's own filters narrow the view further.

Sources are picked from a list of the repositories and Projects the account can reach, with nothing chosen by default.

The Project is the home of the workflow ([ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md)):

- **Scope.** Each chosen Project is a place in the sidebar with its own issue list, board, views (the Project's GitHub views) and documents (the Project's `readme` and the documents of its linked repositories). Pull requests, Actions and Releases can be scoped to its repositories; the Inbox stays global.
- **Create or link.** Every chosen repository belongs to a chosen Project. Adding a repository creates a Project for it by default, with the fields pard knows: Status, Priority, a cycle and an estimate. It can instead be linked to an existing Project, which may hold several repositories, or share the new Project of another repository. Sources asks for it under the repository and does not save while one has no choice; a repository a checked Project already links belongs to it, with nothing to create. A repository chosen before this rule and linked to no chosen Project shows as needing a Project, and the sidebar says so.
- **Import.** For each chosen Project, pard finds which field is status, priority and cycle, and what each status option means, and shows it next to the Project; one click corrects it. A field not found shows a hint, never a blocking step.
- **Adapt.** On request, pard adds what an imported Project lacks, such as a priority field or a cycle.
- **Auto-add.** Always on. An issue created in pard goes into the Project at once. A new issue created elsewhere (on github.com, by an agent) in a linked repository is added by pard on the next sync, whether or not GitHub's own "Auto-add to project" workflow covers it ([ADR-0011](adr/0011-project-is-the-home-of-the-workflow.md)); GitHub's is optional and only helps issues enter while pard is closed. Closed issues are not added: they already show in the Project's scope.
- **Agents.** On request, pard shows a snippet for a repository's agent instructions so agents add their issues to the Project with status and priority. pard never writes it on its own.

Sign-in uses GitHub's device flow. The app copies the one-time code to the clipboard and opens `github.com/login/device` in the browser, so the user only pastes it and approves. If copying fails, clicking the code selects it for manual copying. The app renews the token by itself. The user signs in again only after six months without opening the app.

The same rich editor serves the issue description, comments and documents.

A sidebar on the left holds the navigation on every signed-in page: Inbox, Pull requests, Releases, Actions and Documents, then All issues and the chosen Projects, each opening its tabs: Overview, Issues and its GitHub views (its repositories' documents are not built yet), then Sync now, the palette, Sources, Appearance and Sign out. It also says how the sync is doing: an info button with the details, the first read's progress while it runs, and a card for failed reads and notices. Buttons carry no key labels; their tooltips name the shortcut.

## Keyboard

Single-letter keys, following the conventions keyboard-driven issue trackers already use, so nothing has to be relearned:

- `C` creates, `E` edits, `Enter` opens, `Esc` goes back. `Shift+C` closes the open issue, or reopens a closed one.
- `J`/`K` or arrows move the focus.
- On a Project's tab row, left and right arrows open the previous or next tab (wrapping around), `Home` and `End` the first and last. On the Overview, `E` edits the `readme`: `Ctrl+Enter` (`Cmd+Enter` on macOS) saves and `Esc` cancels, asking first when text would be dropped. `C` still creates.
- `S` changes status, `P` changes priority, `L` changes labels, `A` assigns.
- A right click, `Shift+F10` or the menu key opens the context menu of an issue in the list or on the board: status, priority, open on GitHub, copy the link or the number, for the row or the selection. On a pull request row it offers request reviewer (open pull requests only), open on GitHub, copy the link or the branch name.
- On a new issue GitHub refused, `Enter` opens it in the new-issue form again, with GitHub's reason, to correct and create; `Delete` discards it, after asking.
- `R` writes a comment on the open issue. In a text box, `Ctrl+Enter` (`Cmd+Enter` on macOS) sends and `Esc` leaves, keeping the draft.
- `G I` or `G L` opens the list, `G B` the board (both in the open scope: a Project, on its Issues tab, or All issues), `G P` pull requests, `G R` Releases, `G A` Actions, `G S` Sources and `G N` the Inbox. Switching between list and board keeps filters, selection and focus.
- In the Inbox, `E` marks done (sending `DELETE` to GitHub for remote threads, or dismissing local alerts), `X` toggles selection for bulk actions, `U` marks read, `H` snoozes (in 1 hour, tomorrow or next Monday), `M` mutes, `Z` undoes the last snooze or mute and `Shift+H` shows what is hidden, where `H` and `M` bring it back. `Enter` opens the row's target: an issue, a PR (a check alert lands on its checks), a run on the Actions screen at the attempt the alert names, or a release. When the target is not in pard, focus stays on the row and the app says why.
- On the board, left and right arrows navigate columns. `[` and `]` or Shift with a horizontal arrow move a card to an adjacent status. Dragging a selected card moves the selection.
- `/` focuses search, `Ctrl+K` opens the palette.
- `Ctrl+R` (`Cmd+R` on macOS) or Sync now in the sidebar or the palette checks GitHub at once instead of waiting for the next poll. Unchanged sources answer free `304`s, so it costs nothing when nothing changed, and rate-limit pauses still apply.
- `X` toggles the focused issue. Shift with up/down, J/K or a click extends a range. Esc clears the selection. The palette can select every filtered issue, including rows outside the viewport.
- Bulk status and priority changes match each Project's own option by name, then by meaning when unambiguous. The app reports skipped issues. Shift+C closes open issues in a mixed selection and reopens an all-closed selection.
- Label and assignee menus show shared options. Picking an option present on every selected issue removes it. Otherwise only issues missing the value receive it. Unrelated values are preserved.
- Appearance previews changes immediately. Save persists the theme and fonts locally. Escape backs out of the editor or discards the preview. Imported themes must supply every color token and pass the contrast checks. A new theme is made from a base color, an accent, a contrast and a light or dark mode; those inputs are kept and shown again, until a color is edited by hand, which detaches the theme from them.

## Agents

Agents use GitHub's official MCP server, with the Projects toolset enabled. What an agent changes on GitHub shows up in the app on the next poll; what you change in the app goes to GitHub at once, and the agent sees it the next time it reads.

The app is where you follow the agents' work: a PR an agent opened shows up in the PR list and the inbox, a failed check on it shows the step and the tail of the log, and re-running or merging happens right there, without opening the browser. The documents the agents read (PRD, ADRs, architecture) are the same ones you edit on the Documents screen.

An MCP server of our own only comes in if a gap in the official one (iteration fields, dependencies) really gets in the way.

## Definition of done

- Open the app and see the list: under 1 s, offline.
- Any keyboard action shows on screen in under 50 ms.
- A change made by an agent shows up within 30 s while the window is focused.
- Deleting the cache and syncing again loses nothing; local state lives in a separate file.
- A failed check on one of your PRs shows up in the inbox within 60 s while the window is focused.
- The state of a running Actions run is at most 15 s behind.
- A full day of use with 10 active repositories spends less than 30% of each GitHub rate limit.
- Opening a 2,000-line document and saving it without changes returns the same Markdown, byte for byte.
