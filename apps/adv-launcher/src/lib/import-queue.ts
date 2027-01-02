export interface NetworkImportFolder {
  serverId: string;
  serverIdentity: string;
  path: string;
  syncSaves: boolean;
}

export interface ImportDraft<T> extends NetworkImportFolder {
  key: string;
  status: "pending" | "saved" | "skipped";
  form?: T;
  searched?: boolean;
  saving?: boolean;
  preparing?: boolean;
  linkError?: string;
  savedId?: string;
}

/** Bind a draft to the endpoint and account, not its editable label or password. */
export function importServerIdentity(server: { kind: string; address: string; username: string }): string {
  return JSON.stringify([server.kind, server.address, server.username]);
}

export function markImportSaved<T>(draft: ImportDraft<T>, id: string): void {
  draft.savedId = id;
  draft.status = "saved";
  delete draft.form;
}

/** The lock belongs to the draft even if its confirmation page is destroyed. */
export async function saveImportOnce<T>(draft: ImportDraft<T>, save: () => Promise<void>): Promise<void> {
  if (draft.status !== "pending" || draft.saving) return;
  draft.saving = true;
  try {
    await save();
  } finally {
    draft.saving = false;
  }
}

export function canAutoSearchImport(suggestion: string, query: string, manual: string | null, alreadyStarted: boolean): boolean {
  return !!suggestion && query === suggestion && manual === null && !alreadyStarted;
}

export function appendImportFolders<T>(queue: readonly ImportDraft<T>[], folders: readonly NetworkImportFolder[]): ImportDraft<T>[] {
  const next = [...queue];
  for (const folder of folders) {
    const key = JSON.stringify([folder.serverId, folder.serverIdentity, folder.path]);
    const index = next.findIndex((draft) => draft.key === key);
    if (index < 0) next.push({ ...folder, key, status: "pending" });
    else {
      const draft = next[index]!;
      if (!draft.saving && !draft.preparing && draft.status !== "saved") {
        draft.syncSaves = folder.syncSaves;
        draft.status = "pending";
      }
    }
  }
  return next;
}

export function nextPendingImport<T>(queue: readonly ImportDraft<T>[], current: number, eligible: (draft: ImportDraft<T>) => boolean = () => true): number {
  const pending = (draft: ImportDraft<T>) => draft.status === "pending" && !draft.saving && !draft.preparing && eligible(draft);
  const next = queue.findIndex((draft, index) => index > current && pending(draft));
  return next >= 0 ? next : queue.findIndex(pending);
}
