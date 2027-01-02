import assert from "node:assert/strict";
import test from "node:test";
import { appendImportFolders, canAutoSearchImport, importServerIdentity, markImportSaved, nextPendingImport, saveImportOnce, type ImportDraft } from "./import-queue.ts";

const folder = (path: string, serverId = "nas") => ({ serverId, path, syncSaves: true, serverIdentity: importServerIdentity({ kind: "smb", address: "nas.local", username: "reader" }) });

test("SMB import preserves selection order, drafts and saved items when appending", () => {
  const queue = appendImportFolders<{ title: string }>([], [folder("share/B"), folder("share/A")]);
  queue[0]!.form = { title: "Edited title" };
  queue[1]!.status = "saved";
  const next = appendImportFolders(queue, [folder("share/B"), folder("share/A"), folder("share/B", "other")]);
  assert.deepEqual(next.map((draft) => [draft.serverId, draft.path, draft.status]), [
    ["nas", "share/B", "pending"], ["nas", "share/A", "saved"], ["other", "share/B", "pending"],
  ]);
  assert.equal(next[0]!.form?.title, "Edited title");
  assert.equal(nextPendingImport(next, 0), 2);
  assert.equal(nextPendingImport(next, 2), 0);
});

test("explicit reselection updates sync consent without losing the pending form", () => {
  const item = folder("share/game");
  let queue = appendImportFolders<{ title: string }>([], [item]);
  queue[0]!.form = { title: "Edited" };
  queue = appendImportFolders(queue, [{ ...item, syncSaves: false }]);
  assert.equal(queue[0]!.syncSaves, false);
  assert.equal(queue[0]!.form?.title, "Edited");
  queue = appendImportFolders(queue, [item]);
  assert.equal(queue[0]!.syncSaves, true);
});

test("editing an endpoint or account cannot inherit a draft for the same server ID and path", () => {
  const item = folder("share/game");
  const queue = appendImportFolders<{ title: string }>([], [item]);
  queue[0]!.form = { title: "Old host" };
  const next = appendImportFolders(queue, [{ ...item, serverIdentity: importServerIdentity({ kind: "smb", address: "other.local", username: "other" }) }]);
  assert.equal(next.length, 2);
  assert.equal(next[1]!.form, undefined);
  assert.equal(nextPendingImport(next, -1, (draft) => draft.serverIdentity === next[1]!.serverIdentity), 1);
});

test("a late write and a failed metadata link cannot re-open a saved draft", async (t) => {
  const [draft] = appendImportFolders<{ title: string }>([], [folder("share/game")]);
  assert.ok(draft);
  draft.form = { title: "Edited" };
  const write = Promise.withResolvers<string>();
  const linking = Promise.withResolvers<void>();
  const link = Promise.withResolvers<void>();
  const save = t.mock.fn(async () => {
    markImportSaved(draft, await write.promise);
    linking.resolve();
    try { await link.promise; } catch (error) { draft.linkError = String(error); }
  });
  const originalPage = saveImportOnce(draft, save);
  await saveImportOnce(draft, save);
  assert.equal(save.mock.callCount(), 1);
  write.resolve("g1");
  await linking.promise;
  assert.equal(draft.status, "saved");
  assert.equal(draft.savedId, "g1");
  assert.equal(draft.form, undefined);
  await saveImportOnce(draft, save);
  link.reject(Error("offline"));
  await originalPage;
  assert.equal(save.mock.callCount(), 1);
  assert.match(draft.linkError ?? "", /offline/);
  assert.equal(draft.saving, false);
});

test("a rejected library write leaves the original draft retryable", async () => {
  const [draft] = appendImportFolders<{ title: string }>([], [folder("share/game")]);
  assert.ok(draft);
  draft.form = { title: "Edited" };
  await assert.rejects(saveImportOnce(draft, async () => { throw Error("offline"); }));
  assert.deepEqual(draft.form, { title: "Edited" });
  assert.equal(draft.saving, false);
  assert.equal(draft.status, "pending");
});

test("restored manual input is never eligible for automatic search", () => {
  assert.equal(canAutoSearchImport("Title", "private input", "private input", false), false);
  assert.equal(canAutoSearchImport("Title", "Title", "Title", false), false);
  assert.equal(canAutoSearchImport("Title", "Title", null, true), false);
  assert.equal(canAutoSearchImport("Title", "Title", null, false), true);
});

test("in-flight items cannot be chosen again; a completed write releases the draft form", () => {
  const queue = appendImportFolders<{ cover: string }>([], [folder("share/game")]);
  const draft = queue[0]!;
  draft.form = { cover: "custom cover" };
  draft.saving = true;
  assert.equal(nextPendingImport(queue, -1), -1);
  markImportSaved(draft, "one-entry");
  draft.saving = false;
  assert.equal(draft.savedId, "one-entry");
  assert.equal(draft.form, undefined);
  assert.equal(nextPendingImport(queue, -1), -1);
});

test("reselecting a skipped folder restores its draft without a duplicate", () => {
  const queue: ImportDraft<{ exe: string }>[] = appendImportFolders([], [folder("share/game")]);
  queue[0]!.status = "skipped";
  queue[0]!.form = { exe: "game.exe" };
  assert.equal(nextPendingImport(queue, 0), -1);
  const next = appendImportFolders(queue, [folder("share/game")]);
  assert.equal(next.length, 1);
  assert.equal(next[0]!.status, "pending");
  assert.equal(next[0]!.form?.exe, "game.exe");
});
