import type { Issue } from "../store/store.ts";
import { syncNow } from "./SyncNowButton.tsx";
import { ConfirmDeleteProject, ProjectEditor } from "./ProjectEditor.tsx";
import { ProjectSyncDialog } from "./ProjectSyncDialog.tsx";
import type { useProjects } from "./use-projects.ts";

interface Props {
  projects: ReturnType<typeof useProjects>;
  /** The repositories chosen in Sources. */
  chosen: readonly string[];
  issues: readonly Issue[];
  login: string | null;
  onOpenSources: () => void;
}

/** The dialogs of the pard projects: the editor, the question before a delete and the sync. */
export function ProjectDialogs({ projects, chosen, issues, login, onOpenSources }: Props) {
  const { editor, deleting, sync } = projects;
  return (
    <>
      {editor !== null && (
        <ProjectEditor
          project={editor.project}
          chosen={chosen}
          issues={issues}
          onSaved={projects.saved}
          onClose={projects.closeEditor}
          onOpenSources={onOpenSources}
        />
      )}
      {deleting !== null && (
        <ConfirmDeleteProject name={deleting.name} onDelete={projects.confirmDelete} onCancel={projects.cancelDelete} />
      )}
      {sync.open && (
        <ProjectSyncDialog
          sync={sync.sync}
          login={login}
          onEnable={sync.enable}
          onDisable={sync.disable}
          onLook={sync.look}
          onTryAgain={() => void syncNow.run()}
          onClose={sync.hide}
        />
      )}
    </>
  );
}
