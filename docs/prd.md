# PRD: pard

What the product is and does, who it is for and what is left out. How it is built is in [architecture.md](architecture.md), the delivery order in the [roadmap](roadmap/README.md), and the reason behind each choice in [adr/](adr/README.md).

Name: `pard`, for now, with the header "less noise. more progress." The subheader is "Plan your work. See what needs you next. A keyboard-first GitHub client for developers who work with coding agents." The logo and the app icon, alpha, are in `assets/brand/`. The repository is `kuxyy/pard`.

Reading and navigation follow the active display's refresh rate. On Linux, wheel steps overlap smoothly. Fine gestures and reduced motion keep the platform behavior.

## Problem

Linear has the best issue-tracking experience, but its free plan stops at 250 issues and the paid plan costs from US$ 10 per person a month. GitHub Issues is free, unlimited, already linked to PRs and has an official MCP server, but its interface is slow and unpleasant. The existing clients (Gitsu, githq) charge for the parts that matter or fall short on polish.

On top of that, developers who work with coding agents spend the day following what the agents produce: open PRs, failed checks, Actions runs, versions to publish, decision documents. On GitHub this is spread across tabs, repositories and notification emails. No tool brings it together.

## Goal

A desktop client for the whole GitHub work cycle (issues, pull requests, Actions, releases and documents). Fast, good-looking and keyboard-first, for solo developers and small teams who work with agents. Runs on Windows, macOS and Linux.

Pard Dark is the default theme, with more built-in themes and custom themes ([ADR-0009](adr/0009-visual-identity-and-themes.md)).

At any moment, the app answers two questions: **what is left to do** (issues and projects) and **what needs my attention now** (a PR to review, a failed check, a stuck run, a pending release).

GitHub is the whole backend. The app has no server of its own, and using it is free, without limits.

## User

A solo developer, or a small team, who owns the repositories, delegates much of the coding to agents (Claude Code, Codex) and uses the app to plan, follow and close their work. Lives on the keyboard.

## Principles

1. **GitHub is the source of truth for what it stores.** The local cache can be deleted and rebuilt at any time.
2. **Every read comes from local disk.** The UI never waits on the network to show something.
3. **Every write is optimistic.** The UI changes immediately; GitHub's response confirms or rolls back, with no re-fetch ([ADR-0005](adr/0005-optimistic-writes-without-refetch.md)).
4. **Everything by keyboard.** No action requires a mouse.
5. **The rate limit is a budget.** The app runs all day well below GitHub's 5,000 per hour, leaving room for the agents that use the same account ([ADR-0004](adr/0004-rate-limit-budget.md)).
6. **What only the app knows stays apart.** Snooze, mute, drafts, projects, themes and preferences live in a local state store separate from the cache, because GitHub doesn't store them ([ADR-0003](adr/0003-sqlite-cache-and-local-state.md)).
7. **No setup.** Sign in, choose repositories, work. Anything more is optional.

## Out of the first version

- Accounts of our own, permissions and real-time collaboration.
- Mobile and web versions.
- Roadmap, timeline and charts.
- AI features inside the app.
- An MCP server of its own (agents use GitHub's official MCP server).
- Line-by-line code review (diff with inline comments). The app shows the changed files and opens the diff in the browser or the editor.
- Editing workflow files and configuring runners.
- Webhooks: with no server, everything arrives by polling.

## From Linear to GitHub

Where each concept lives for people coming from Linear ([ADR-0012](adr/0012-issue-carries-its-own-planning.md), [ADR-0013](adr/0013-pard-projects-group-issues.md)).

| Linear concept | In pard |
|---|---|
| Workspace | Account or organization |
| Team | Repository (numbering, labels, permissions) |
| Project | A pard project: one or more repositories, or parts of one split by label |
| Issue `DEV-123` | Issue `#123` of the repository |
| Status | The issue's status on GitHub |
| Priority | The Priority issue field |
| Estimate | The Effort issue field |
| Cycle, milestone | Milestone, usually with a due date |
| Sub-issue | Native sub-issue |
| Label | Label |
| Blocks / blocked by | Native issue dependency |
| Linked PR | `Closes #123` in the PR |
| Inbox | GitHub notifications |
| CI integration | Checks and Actions runs |
| Release / changelog | GitHub release |
| Documents | Markdown files in the repository ([ADR-0007](adr/0007-documents-as-markdown-in-repo.md)) |

## Screens

1. **Issue list.** The issues of the open scope: a project, All issues or Not in a project. Grouped by status, filtered by label, priority, milestone and text. The start screen.
2. **Board.** The same issues in columns by status, moved by keyboard or by drag. A card shows the state of its open pull request.
   **Timeline.** The same issues, grouped as the list, on a horizontal axis by the due date of their milestone (an issue has no dates of its own, ADR-0012): a point per issue, a flag per milestone, a line for today, weeks or months, scrolling sideways. Issues with no date are in a last group, `No dates`. Read-only.
   **Split.** The list on the left and the open issue on the right, so `J`/`K` walk the issues without leaving the list. In a narrow window one pane shows at a time. All four views (List, Board, Timeline, Split) are on All issues and on every project's page.
3. **Issue detail.** Title, description in the rich editor, fields on the side, sub-issues, linked PRs with their check status, and comments.
4. **Command palette** (`Ctrl+K`). Every action in the app is reachable from it.
5. **Create issue** (`C`). A quick modal with title, description and fields.
6. **All issues.** One list with every issue of every chosen repository.
7. **Inbox.** GitHub notifications and the app's own alerts in one GitHub-style columned list (unread dot, selection checkbox, subject icon, repo/title, reason, avatars, relative time): a PR asking for your review, a review received, a failed check on your PR, a run that failed or got stuck, a mention, a draft release. Mark as done (syncing `DELETE /notifications/threads/{id}` to GitHub, individually or in bulk), mark as read, snooze, mute the thread and open the item, all by keyboard.
8. **PR list.** Two-pane Reviews layout (list on the left, detail on the right). Open PRs are grouped by what they wait for, `Ready to merge` first, expanded by default; `Merged` and `Closed` groups are collapsed by default. Filter by author (you, agents, others), repository and label: the text field, the author switch, a chip for each filter on and, at the right, the filter icon (repository and label) sit in one bar across both panes, and the list's column grows with the window. Active check icons animate continuously.
9. **PR detail.** Top bar with diff stats (`+N -M`), `Overview` and `Files` tabs, metadata strip (Status with purple `Merged` and red `Closed`, Reviewers with `+ Add reviewer` searchable picker, Checks with searchable popover showing groups, durations and re-run failing, Branch), `Resolves` card for closing issues, Markdown description (title and description editable in place, like an issue's: optimistic, one write per text, GitHub's newer text wins over a stale edit), checks with the failed step, changed files with line counts, comments and timeline. Actions: edit title and description, comment (edit or delete your own comments), approve, request changes, request reviewer, mark ready, convert to draft, re-run failed checks, merge (with the repository's default method) and delete the branch.
10. **Actions.** Filtered runs list (`Workflow`, `Event`, `Status`, `Branch`, `Actor`, all behind one `Filter` button that shows how many are on, so the toolbar stays on one line in a narrow window) with animated active icons, PR-matched subtitles (the full text on a tooltip when cut), branch pills, timestamps and durations. Runs are selected like issues: a checkbox, `X`, `Shift+J`/`Shift+K` or Shift+arrows for a range, Shift click, `Ctrl+A` (`Cmd+A` on macOS) for all and `Esc` to clear; a run a filter hides is unchecked. A floating pill then offers `Re-run failed jobs` (`R`) and `Cancel run` (`C`) for the whole selection: each applies to the runs that can take it, and once every write has answered a line says how many went through, how many failed and why, and how many it skipped. The runs that failed stay checked, and no second command is sent while one is in flight. Opening a run switches to a two-pane view: jobs on the left, and the selected job's bordered steps card with durations and expandable failed-step log tail on the right. Actions: re-run (all or only the failed jobs), cancel and trigger a workflow with `workflow_dispatch`, filling in its inputs.
11. **Releases.** The hint bar names the keys of the page (`J K` move, `T` draft from tag, `M` draft from milestone, `E` edit a draft) and, with the composer open, `N` notes and `Esc` close. Releases and tags per repository, with what went in since the last one (PRs and closed issues). Actions: create a draft from a tag or a milestone, generate notes with GitHub, edit and publish. A draft works like one in e-mail: what is typed is saved in pard at once, and only "Send draft to remote" puts it on GitHub. Until then it is at the top of the list, marked as not sent, opens again with everything typed (also after a restart) and can be discarded. The same goes for text typed over a draft already on GitHub, which cannot be published until that text is sent or discarded.
12. **Documents.** The tree of Markdown files in a chosen folder of each repository (default `docs/`). Opens straight into the rich editor: the Markdown is rendered and edited in place, with headings, lists, tables, code, links and issue mentions (`#123`). The draft is saved to disk on every keystroke; sending it to GitHub makes a commit. Full-text search across all documents.
13. **Settings.** Sign-in, chosen repositories, projects and their sync, theme (pick, create, duplicate, edit, import), UI font and mono font, sync status and rate-limit usage.

Sources are picked from a list of the repositories the account can reach, with nothing chosen by default.

Planning needs no setup ([ADR-0012](adr/0012-issue-carries-its-own-planning.md)):

- **Status.** Backlog, Todo, In progress, In review, Done and Not planned, the same everywhere. An issue created anywhere is born in Backlog, with pard open or closed. GitHub moves it when someone is assigned or a pull request is linked.
- **Priority and estimate.** The owner's Priority and Effort issue fields. An owner without them sees one hint with a link to the GitHub page where a button creates them.
- **Milestone.** An open milestone of the issue's repository. One title in several repositories is one choice. The menu shows its date, and says when it is overdue.
- **Several issues at once.** A change goes to all of them or to none. An option that some of their repositories lack is listed but cannot be picked, and says which repository lacks it.
- **Pull request state.** An issue with an open linked pull request shows what it waits for: Draft, Checks failed, Changes requested, Conflicts, Checks running, Needs review, Ready to merge, Blocked or Checking. It opens the pull request.

Projects group issues ([ADR-0013](adr/0013-pard-projects-group-issues.md)):

- **Create.** A name (suggested from the repositories until one is typed), an icon, an optional color (saved views take one too) and what goes in: whole repositories, or a repository narrowed to a label. Projects are optional, and a repository works without one.
- **Scope.** Each project is a place in the sidebar with its own list and board. Pull requests, Actions and Releases can be scoped to its repositories; the Inbox stays global. An issue created in a project that takes a label gets that label.
- **Not in a project.** Once there is a project, the issues of chosen repositories that none holds have their own place, so nothing an agent creates is lost.
- **Sync.** On request, projects are kept in a private repository of the user's own account and show on their other computers. Sharing that repository shares the projects with a team.
- **Copy from a GitHub Project.** On request, once: pard shows what would change (status, priority, estimate, and iterations to milestones) and what stays out and why, then writes it to the issues. What an issue already has wins, no issue is closed or reopened, and no milestone is created. It asks GitHub for the permission to read Projects only then. The GitHub Project stays as it was.

Sign-in uses GitHub's device flow. The app copies the one-time code to the clipboard and opens `github.com/login/device` in the browser, so the user only pastes it and approves. If copying fails, clicking the code selects it for manual copying. The app renews the token by itself. The user signs in again after six months without opening the app, or when GitHub refuses the token and its renewal: the app then forgets the token, keeps the local data and shows the sign-in screen with the reason. A network failure while renewing never signs the user out.

The same rich editor serves the issue description, comments and documents.

A sidebar on the left holds the navigation on every signed-in page, focused on projects: a `pard` header menu (Sync now, Sources, Appearance, Sign out) with quick `Commands` and `New issue` buttons, `Inbox` pinned at the top, a collapsible and customizable `Workspace` section (`Views`, `All issues`, `Pull requests`, and a collapsible `More` drawer holding `Actions`, `Releases` and `Documents`), expandable `Projects` groups (each revealing its `Issues` and any saved views pinned to that project, plus `Not in a project`), and a minimal sync status footer (`i`, first-read ring, and failed-read notices). Saved views store an icon, filters and a layout (List, Board, Timeline or Split) in `state.db`, can be created from the Views screen or straight from the issues of All issues or of a project (the `+` beside the filters, which takes the scope, the view and the filters on screen), and pinning a view places it inside its project in the sidebar rather than a separate Favorites tab. The issue list keeps its title search in sight; its other filters (status, label, priority, milestone, repository) sit behind one filter icon, and each one that is on shows as a chip that takes it off. A project and a view can wear any Keyline icon; the icon picker shows suggested ones and then groups, most likely first, and finds any by name. Buttons carry no key labels; their tooltips name the shortcut.

## Keyboard

Single-letter keys, following the conventions keyboard-driven issue trackers already use, so nothing has to be relearned:

- `C` creates, `E` edits, `Enter` opens, `Esc` goes back. `Shift+C` closes the open issue, or reopens a closed one.
- `J`/`K` or arrows move the focus.
- While text is edited, `Ctrl+Z` and `Ctrl+Shift+Z` (or `Ctrl+Y`) undo and redo it, and with the focus in no field the property keys still work. After a save, `Ctrl+Z` on the open issue puts back the title and description from before it, once. Leaving a page with unsaved text asks first; editing never disables the sidebar.
- `S` changes status, `P` priority, `M` milestone, `Shift+E` estimate, `L` changes labels, `A` assigns.
- A click on an issue in the list, timeline or board picks it; a click on the issue it picked (or a double click) opens it.
- A click on a list row's priority or status opens that field's menu under it, for the row or, on a checked row, the selection. A row changed in pard (by click, key, menu or bulk) stays where it was in the list, its new status and priority drawn, so a wrong pick can be put back in place; the rows settle when an issue is opened, the view or a filter changes, or the person leaves the page or the scope.
- A right click, `Shift+F10` or the menu key opens the context menu of an issue in the list or on the board: status, priority, estimate, milestone, open on GitHub, copy the link or the number, delete, for the row or the selection. On a pull request row it offers request reviewer (open pull requests only), open on GitHub, copy the link or the branch name.
- On a new issue GitHub refused, `Enter` opens it in the new-issue form again, with GitHub's reason, to correct and create; `Delete` discards it, after asking. On any other issue, or on the checked rows, `Delete` deletes them on GitHub for good, after asking (only a repository admin may: GitHub's refusal brings the issue back with its reason).
- `R` writes a comment on the open issue. In a text box, `Ctrl+Enter` (`Cmd+Enter` on macOS) sends and `Esc` leaves, keeping the draft.
- `G I` or `G L` opens the list, `G B` the board, `G T` the timeline, `G D` the split (all in the open scope), `G V` saved views, `G P` pull requests, `G R` Releases, `G A` Actions, `G S` Sources and `G N` the Inbox. Switching between the views keeps filters, selection and focus.
- In the Inbox, `E` marks done (sending `DELETE` to GitHub for remote threads, or dismissing local alerts; with rows checked, `E` and `U` act on all of them, one write each), `X` toggles selection for bulk actions (as in the issue list, Shift with `J`/`K` or the arrows, or a Shift+click, extends a range from the anchor, `Ctrl+A` (`Cmd+A` on macOS) or the Select all checkbox in the bar checks every row, and `Esc` clears the selection before it leaves the Inbox), `U` marks read, `H` snoozes (in 1 hour, tomorrow or next Monday), `M` mutes, `Z` undoes the last snooze or mute and `Shift+H` shows what is hidden, where `H` and `M` bring it back. `Enter` opens the row's target: an issue, a PR (a check alert lands on its checks), a run on the Actions screen at the attempt the alert names, or a release. When the target is not in pard, focus stays on the row and the app says why.
- On the board, left and right arrows navigate columns. `[` and `]` or Shift with a horizontal arrow move a card to an adjacent status. Dragging a selected card moves the selection.
- `/` focuses search, `Ctrl+K` opens the palette.
- `Ctrl+R` (`Cmd+R` on macOS) or Sync now in the sidebar or the palette checks GitHub at once instead of waiting for the next poll. Unchanged sources answer free `304`s, so it costs nothing when nothing changed, and rate-limit pauses still apply.
- `X` toggles the focused issue. Shift with up/down, J/K or a click extends a range. Esc clears the selection. The palette can select every filtered issue, including rows outside the viewport.
- `Ctrl+A` (`Cmd+A` on macOS) checks every issue the list shows, in the Inbox, Actions and All issues alike (one shortcut, `list.selectAll`); typed in a field or the editor it still selects the text. An item that a filter, a fold or a sync hides is unchecked.
- A bulk change picks one value for every selected issue, matched by name in each repository. If one repository lacks it, nothing changes and the app names it. Shift+C closes open issues in a mixed selection and reopens an all-closed selection.
- Label and assignee menus show shared options. Picking an option present on every selected issue removes it. Otherwise only issues missing the value receive it. Unrelated values are preserved.
- Appearance previews changes immediately. Save persists the theme and fonts locally. Escape backs out of the editor or discards the preview. Imported themes must supply every color token and pass the contrast checks. A new theme is made from a base color, an accent, a contrast and a light or dark mode; those inputs are kept and shown again, until a color is edited by hand, which detaches the theme from them.

## Agents

Agents use GitHub's official MCP server or `gh`, with no extra scope. What an agent changes on GitHub shows up in the app on the next poll; what you change in the app goes to GitHub at once, and the agent sees it the next time it reads.

The app is where you follow the agents' work: a PR an agent opened shows up in the PR list and the inbox, a failed check on it shows the step and the tail of the log, and re-running or merging happens right there, without opening the browser. The documents the agents read (PRD, ADRs, architecture) are the same ones you edit on the Documents screen.

An MCP server of our own only comes in if a gap in the official one really gets in the way.

## Definition of done

- Open the app and see the list: under 1 s, offline.
- Any keyboard action shows on screen in under 50 ms.
- A change made by an agent shows up within 30 s while the window is focused.
- Deleting the cache and syncing again loses nothing; local state lives in a separate file.
- A failed check on one of your PRs shows up in the inbox within 60 s while the window is focused.
- The state of a running Actions run is at most 15 s behind.
- A full day of use with 10 active repositories spends less than 30% of each GitHub rate limit.
- Opening a 2,000-line document and saving it without changes returns the same Markdown, byte for byte.
