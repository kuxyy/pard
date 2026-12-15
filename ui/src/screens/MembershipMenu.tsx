import { useEffect, useMemo, useState } from "react";
import { commands } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { Issue } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { Avatar } from "./Avatar.tsx";
import { ChoiceMenu, type Anchor } from "./FieldMenu.tsx";
import { labelColor } from "./issue-detail.ts";
import { membershipChoices, withMembership, type Membership, type MembershipChoice, type RepositoryOptions } from "./membership.ts";

export interface MembershipTarget {
  field: Membership;
  issues: Issue[];
  anchor: Anchor;
}

/** Use values already on synced issues immediately, including while offline. */
function knownOptions(store: StoreHandle["store"], repos: string[]) {
  const options = new Map<string, RepositoryOptions>();
  for (const repo of repos) options.set(repo, { labels: [], assignees: [] });
  for (const issue of store.issues.values()) {
    const local = options.get(issue.repo);
    if (local) {
      local.labels.push(...issue.labels);
      local.assignees.push(...issue.assignees);
    }
  }
  return options;
}

export function MembershipMenu({ target, store, onClose, onPicked, onProblem }: {
  target: MembershipTarget;
  store: StoreHandle;
  onClose: () => void;
  /** An option was picked, rather than the menu left. */
  onPicked?: () => void;
  onProblem: (message: string) => void;
}) {
  const { field, issues, anchor } = target;
  const repos = useMemo(() => [...new Set(issues.map((issue) => issue.repo))], [issues]);
  const [options, setOptions] = useState(() => knownOptions(store.store, repos));
  const [empty, setEmpty] = useState("Checking repository…");
  useEffect(() => {
    let active = true;
    commands.repoIssueOptions(repos).then(
      (results) => {
        if (!active) return;
        setOptions((known) => {
          const merged = new Map(known);
          for (const result of results) merged.set(result.repo, result);
          return merged;
        });
        setEmpty(repos.length > 1 ? `No shared ${field}` : `No ${field} available`);
      },
      () => { if (active) setEmpty(`No cached ${field}`); },
    );
    return () => { active = false; };
  }, [field, repos]);

  const choices = useMemo(() => membershipChoices(field, issues, options), [field, issues, options]);
  const pick = (choice: MembershipChoice) => {
    onPicked?.();
    onClose();
    const ids = [...choice.changes.keys()];
    const release = store.edit((current) => withMembership(current, choice));
    const change = field === "labels" ? commands.changeIssueLabels : commands.changeIssueAssignees;
    change(ids, choice.remove ? [] : [choice.name], choice.remove ? [choice.name] : []).then(
      (queued) => {
        release();
        if (!queued) store.refresh("Issues", ids);
      },
      (error: unknown) => {
        release();
        store.refresh("Issues", ids);
        onProblem(problemText(error));
      },
    );
  };
  const labels = field === "labels";
  return <ChoiceMenu
    anchor={anchor}
    title={`Change ${field} for ${issues.length} ${issues.length === 1 ? "issue" : "issues"}`}
    search={labels ? "Find a label" : "Find an assignee"}
    placeholder={labels ? "Change labels…" : "Assign issue…"}
    field={labels ? "Labels" : "Assignees"}
    choices={choices}
    empty={empty}
    selected={(choice) => choice.remove}
    marker={({ value }) => "login" in value
      ? <Avatar assignee={value} size={14} />
      : <span aria-hidden="true" className="label-dot" style={{ backgroundColor: labelColor(value.color) ?? "var(--text-muted)" }} />}
    onPick={pick}
    onClose={onClose}
  />;
}
