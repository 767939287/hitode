<script lang="ts">
  import { onDestroy } from "svelte";
  import { device } from "../lib/device.svelte";
  import { saveSetupProblem } from "../lib/save-sync.svelte";
  import { t } from "../lib/i18n.svelte";
  import { initialSmbPath, network, networkError, type ServerChild } from "../lib/network.svelte";
  import { nav } from "../lib/nav.svelte";
  import Icon from "./Icon.svelte";
  import { storageSize } from "../lib/storage";
  import { segGlide } from "../lib/seg-glide";
  import {
    defaultImportSetName,
    executeImport,
    formatAnchor,
    formatSkipReason,
    pickImportSources,
    pickSaveLocation,
    previewImport,
    type Anchor,
    type ImportMode,
    type ImportPlan,
    type LocationKind,
  } from "../lib/saves.svelte";

  interface Props {
    gameId: string;
    activeSetId: string;
    onclose: () => void;
    onsetup?: (reason: unknown) => Promise<void>;
    onimported: () => Promise<void> | void;
  }

  let { gameId, activeSetId, onclose, onimported, onsetup }: Props = $props();

  let paths = $state<string[]>([]);
  let plan = $state<ImportPlan | null>(null);
  let loading = $state(false);
  let running = $state(false);
  function releaseStage() {
    const path = stagedPath;
    stagedPath = null;
    if (path) void network.releaseImportStage(path).catch(() => {});
  }

  function close() {
    if (running) return;
    invalidateSource();
    onclose();
  }

  onDestroy(() => {
    destroyed = true;
    cancelDownload();
    importGeneration++;
    browseGeneration++;
    if (!running) releaseStage();
  });

  $effect(() => nav.onBack(() => {
    if (showRemote) backRemote();
    else close();
    return true;
  }));
  let error = $state("");

  let selectedFiles = $state<Record<string, boolean>>({});
  let selectedRegs = $state<Record<string, boolean>>({});

  let asNewSet = $state(true);
  let confirmedActiveWrite = $state(false);
  let newSetName = $state("");
  let revertAfterRun = $state(false);
  let mode = $state<ImportMode>("replace");
  let pullingRemote = $state(false);
  let downloadTask: string | null = null;

  function cancelDownload() {
    const task = downloadTask;
    downloadTask = null;
    if (task) void network.cancelImportStage(task).catch(() => {});
  }
  let remoteServer = $state("");
  let remotePath = $state("");
  let showRemote = $state(false);
  let remoteChildren = $state<ServerChild[]>([]);
  let remoteSelection = $state<string[]>([]);
  let remoteLabel = $state("");
  let browsingRemote = $state(false);
  let browseGeneration = 0;
  let stagedPath = $state<string | null>(null);
  let isRemoteSource = $derived(stagedPath !== null);
  let importGeneration = 0;
  let destroyed = false;
  const sourceBusy = $derived(loading || pullingRemote || running);

  function invalidateSource() {
    cancelDownload();
    importGeneration++;
    plan = null;
    paths = [];
    loading = false;
    pullingRemote = false;
    releaseStage();
  }

  function resetBrowse() {
    browseGeneration++;
    browsingRemote = false;
    remoteChildren = [];
    remoteSelection = [];
  }

  let editingTarget = $state(false);
  let overrideAnchor = $state<Anchor>("gameDir");
  let overridePath = $state("");
  let overrideKind = $state<LocationKind>("directory");
  let previewOverride = $state<{ overrideAnchor: Anchor | null; overridePath: string | null; overrideKind: LocationKind | null }>({
    overrideAnchor: null, overridePath: null, overrideKind: null,
  });
  let previewDraft = $state("");
  let previewSetId = $state("");
  const targetDraft = $derived(JSON.stringify([overrideAnchor, overridePath.trim(), overrideKind]));

  const ANCHORS: Anchor[] = ["gameDir", "userProfile", "programData", "programFiles", "driveCRoot"];

  let currentOrigin = $state<{ serverId: string; path: string; savePath: string | null } | null>(null);
  const smbServers = $derived(network.servers.filter((server) => server.kind === "smb"));
  const remoteTitle = $derived(smbServers.find((server) => server.id === remoteServer)?.name ?? "SMB");
  const sourceLabel = $derived.by(() => {
    if (!paths.length) return "";
    if (isRemoteSource) return remoteLabel;
    const first = paths[0] ?? "";
    const name = first.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? first;
    return paths.length > 1 ? t("{0} 等 {1} 项", name, paths.length) : name;
  });

  const needsTarget = $derived(plan?.confidence === "needsTarget");
  const canExecute = $derived.by(() => {
    if (!plan || sourceBusy || browsingRemote || needsTarget || targetDraft !== previewDraft) return false;
    if (isRemoteSource && !asNewSet && !confirmedActiveWrite) return false;
    const anyFile = plan.entries.some((f) => selectedFiles[f.sourceRel]);
    const allowRegistry = !(isRemoteSource && asNewSet);
    const anyReg = allowRegistry && !device.windowsNative && plan.regFiles.some((r) => selectedRegs[r.sourceRel]);
    return anyFile || anyReg || (allowRegistry && device.windowsNative && plan.packageRegistryKeys.length > 0);
  });

  async function loadPreview(nextPaths: string[], useOverride: boolean, generation = ++importGeneration) {
    loading = true;
    if (!useOverride) plan = null;
    previewDraft = "";
    confirmedActiveWrite = false;
    error = "";
    const path = useOverride ? overridePath.trim() : "";
    const requestedTarget = {
      overrideAnchor: path ? overrideAnchor : null,
      overridePath: path || null,
      overrideKind: path ? overrideKind : null,
    };
    try {
      const setId = activeSetId;
      const nextPlan = await previewImport(gameId, nextPaths, { setId, ...requestedTarget });
      if (generation !== importGeneration) return;
      plan = nextPlan;
      mode = isRemoteSource ? "merge" : nextPlan.suggestedMode;
      if (!newSetName.trim() || !useOverride) {
        newSetName = defaultImportSetName(nextPlan, isRemoteSource ? [remoteLabel] : nextPaths);
      }
      if (nextPlan.targetAnchor) overrideAnchor = nextPlan.targetAnchor;
      if (nextPlan.targetPath) overridePath = nextPlan.targetPath;
      if (nextPlan.targetKind) overrideKind = nextPlan.targetKind;
      confirmedActiveWrite = false;
      previewOverride = requestedTarget;
      previewSetId = setId;
      previewDraft = targetDraft;
      editingTarget = nextPlan.confidence === "needsTarget";

      const fileMap: Record<string, boolean> = {};
      for (const f of nextPlan.entries) fileMap[f.sourceRel] = f.selected;
      selectedFiles = fileMap;

      const regMap: Record<string, boolean> = {};
      for (const r of nextPlan.regFiles) regMap[r.sourceRel] = !device.windowsNative && r.selected;
      selectedRegs = regMap;
    } catch (e) {
      if (generation === importGeneration) {
        error = String(e);
        if (stagedPath && !useOverride) invalidateSource();
      }
    } finally {
      if (generation === importGeneration) loading = false;
    }
  }

  async function pickSource(folder: boolean) {
    if (sourceBusy || browsingRemote) return;
    const generation = ++importGeneration;
    loading = true;
    error = "";
    try {
      const picked = await pickImportSources(folder);
      if (generation !== importGeneration || !picked.length) return;
      releaseStage();
      paths = picked;
      overridePath = "";
      newSetName = "";
      await loadPreview(picked, false, generation);
    } catch (e) {
      if (generation === importGeneration) error = String(e);
    } finally {
      if (generation === importGeneration) loading = false;
    }
  }

  async function openRemote() {
    if (sourceBusy) return;
    showRemote = true;
    resetBrowse();
    remoteServer = "";
    remotePath = "";
    currentOrigin = null;
    browsingRemote = true;
    error = "";
    const generation = browseGeneration;
    try {
      await network.load();
      const origin = await network.currentOrigin(gameId);
      if (generation !== browseGeneration) return;
      currentOrigin = origin;
      if (origin) void browseRemote(origin.serverId, origin.savePath ?? origin.path);
      else if (smbServers.length === 1) {
        const [server] = smbServers;
        if (server) void browseRemote(server.id, initialSmbPath(server).join("/"));
      }
    } catch (e) {
      if (generation === browseGeneration) error = networkError(e);
    } finally {
      if (generation === browseGeneration) browsingRemote = false;
    }
  }

  function backRemote() {
    if (pullingRemote || loading) {
      invalidateSource();
      error = "";
      return;
    }
    if (remotePath) {
      void browseRemote(remoteServer, remotePath.split("/").slice(0, -1).join("/"));
      return;
    }
    resetBrowse();
    error = "";
    if (remoteServer) remoteServer = "";
    else showRemote = false;
  }

  function leaveRemote() {
    if (pullingRemote || loading) invalidateSource();
    resetBrowse();
    error = "";
    showRemote = false;
  }

  async function browseRemote(server: string, path: string) {
    if (sourceBusy) return;
    resetBrowse();
    remoteServer = server;
    remotePath = path;
    const generation = ++browseGeneration;
    browsingRemote = true;
    error = "";
    try {
      const listed = await network.browse(remoteServer, path, true);
      if (generation !== browseGeneration) return;
      remoteChildren = listed;
    } catch (e) {
      if (generation === browseGeneration) error = networkError(e);
    } finally {
      if (generation === browseGeneration) browsingRemote = false;
    }
  }

  async function pullRemote() {
    const server = remoteServer;
    const path = remotePath;
    const files = [...remoteSelection];
    const [firstFile] = files;
    if (!server || !path || !firstFile || sourceBusy || browsingRemote) return;
    invalidateSource();
    const generation = importGeneration;
    pullingRemote = true;
    error = "";
    const task = crypto.randomUUID();
    downloadTask = task;
    try {
      const staged = await network.stageForImport(server, path, files, task);
      if (generation !== importGeneration) {
        if (staged) await network.releaseImportStage(staged).catch(() => {});
        return;
      }
      if (!staged) throw new Error(t("远端存档下载失败"));
      stagedPath = staged;
      remoteLabel = files.length === 1 ? firstFile : t("{0} 等 {1} 项", firstFile, files.length);
      paths = [staged];
      overridePath = "";
      newSetName = "";
      asNewSet = true;
      revertAfterRun = false;
      await loadPreview(paths, false, generation);
      if (generation === importGeneration && plan) showRemote = false;
    } catch (e) {
      if (generation === importGeneration) error = networkError(e);
    } finally {
      if (downloadTask === task) downloadTask = null;
      if (generation === importGeneration) pullingRemote = false;
    }
  }

  async function pickTargetFolder() {
    if (sourceBusy || browsingRemote) return;
    const generation = ++importGeneration;
    loading = true;
    error = "";
    try {
      const resolved = await pickSaveLocation(gameId);
      if (generation !== importGeneration || !resolved) return;
      overrideAnchor = resolved.anchor;
      overridePath = resolved.path;
      overrideKind = resolved.kind;
      if (paths.length) await loadPreview(paths, true, generation);
    } catch (e) {
      if (generation === importGeneration) error = String(e);
    } finally {
      if (generation === importGeneration) loading = false;
    }
  }

  async function applyManualTarget() {
    if (sourceBusy || browsingRemote || !paths.length || !overridePath.trim()) return;
    await loadPreview(paths, true);
  }

  async function submit() {
    if (!plan || !canExecute) return;
    running = true;
    error = "";
    try {
      const chosenFiles = plan.entries
        .filter((f) => selectedFiles[f.sourceRel])
        .map((f) => f.sourceRel);
      const chosenRegs = plan.regFiles
        .filter((r) => selectedRegs[r.sourceRel])
        .map((r) => r.sourceRel);
      await executeImport(gameId, {
        paths,
        targetSetId: asNewSet ? null : activeSetId,
        createNewSetName: asNewSet ? (newSetName.trim() || t("导入存档")) : null,
        switchToNewSet: asNewSet && !isRemoteSource,
        revertAfterRun: asNewSet && !isRemoteSource && revertAfterRun,
        mode: asNewSet ? "replace" : mode,
        ...previewOverride,
        overrideStripPrefix: plan.stripPrefix,
        selectedFiles: chosenFiles,
        selectedRegFiles: isRemoteSource && asNewSet ? [] : chosenRegs,
        allowEmptyOverwrite: false,
      }, {
        setId: previewSetId,
        destinations: Object.fromEntries(plan.entries.filter((f) => selectedFiles[f.sourceRel])
          .map((f) => [f.sourceRel, [f.destAnchor, f.destPath]])),
      });
      await onimported();
      releaseStage();
      onclose();
    } catch (e) {
      if (device.windowsNative && onsetup && saveSetupProblem(e)) {
        onclose();
        await onsetup(e);
      } else {
        error = String(e);
      }
    } finally {
      running = false;
      if (destroyed) releaseStage();
    }
  }
</script>

<div class="imp">
  <div class="imp-top">
    <div class="imp-head">
      <h2>{showRemote ? t("从 SMB 选择存档") : t("导入存档")}</h2>
      {#if !showRemote && sourceLabel}<div class="mono ellipsis">{sourceLabel}</div>{/if}
    </div>
    <button class="icon-btn" aria-label={t("关闭")} onclick={close} disabled={running}>
      <Icon name="close" stroke={1.5} />
    </button>
  </div>

  <div class="imp-body">
    {#if error}<p class="err" role="alert">{error}</p>{/if}

    {#if showRemote}
      <div class="pick-row">
        {#if remoteServer}<button class="quiet" onclick={backRemote} disabled={sourceBusy}>{remotePath ? t("返回上级") : t("SMB 服务器")}</button>{/if}
        {#if currentOrigin && (remoteServer !== currentOrigin.serverId || remotePath !== (currentOrigin.savePath ?? currentOrigin.path))}
          {@const origin = currentOrigin}
          <button class="quiet" disabled={sourceBusy} onclick={() => void browseRemote(origin.serverId, origin.savePath ?? origin.path)}>{t("使用当前游戏来源")}</button>
        {/if}
      </div>
      {#if remoteServer}
        <div class="remote-location mono">{remoteTitle}{remotePath ? ` / ${remotePath}` : ""}</div>
        <p class="muted">{t("这里只选择单独的存档文件。ZIP 和 HTSAVE 请下载到本机后，从「选择文件」导入。")}</p>
      {/if}
      {#if browsingRemote}
        <p class="muted" role="status">{t("正在浏览…")}</p>
      {:else if !remoteServer}
        <div class="remote-list">
          {#each smbServers as server (server.id)}
            <button class="quiet remote-child" onclick={() => void browseRemote(server.id, initialSmbPath(server).join("/"))}>
              <Icon name="disk" size={18} /><span>{server.name}</span>
            </button>
          {:else}
            <p class="muted">{t("请先在网络页面添加 SMB 服务器。")}</p>
          {/each}
        </div>
      {:else}
        <div class="remote-list">
          {#each remoteChildren as child}
            {#if child.directory}
              <button class="quiet remote-child" disabled={sourceBusy} onclick={() => void browseRemote(remoteServer, remotePath ? `${remotePath}/${child.name}` : child.name)}>
                <Icon name="folder" size={18} /><span>{child.name}</span>
              </button>
            {:else if child.selectable}
              <label class="item remote-child">
                <input type="checkbox" value={child.name} bind:group={remoteSelection} disabled={sourceBusy} />
                <span class="name">{child.name}</span><span class="size">{storageSize(child.size)}</span>
              </label>
            {/if}
          {/each}
          {#if !error && !remoteChildren.some((child) => child.directory || child.selectable)}
            <p class="muted">{t("此目录没有可选文件。")}</p>
          {/if}
        </div>
      {/if}
      <div class="foot">
        <button class="quiet" onclick={leaveRemote}>{t("取消")}</button>
        <button class="primary" disabled={sourceBusy || browsingRemote || !remoteSelection.length} onclick={() => void pullRemote()}>
          {pullingRemote ? t("正在下载…") : t("预览所选文件（{0}）", remoteSelection.length)}
        </button>
      </div>
    {:else}
      <div class="pick-row">
        <button class="secondary" disabled={sourceBusy} onclick={() => void pickSource(false)}>{t("选择文件…")}</button>
        <button class="quiet" disabled={sourceBusy} onclick={() => void pickSource(true)}>{t("选择存档文件夹…")}</button>
        <button class="quiet" disabled={sourceBusy} onclick={() => void openRemote()}>{t("从 SMB 选择存档")}</button>
      </div>
    {/if}

    {#if !showRemote && loading}
      <p class="muted">{t("正在处理…")}</p>
    {:else if !showRemote && plan}
      <div class="sec">
        <div class="row">
          <span class="lbl">{t("目标目录")}</span>
          <div class="target-val">
            {#if plan.targetAnchor && plan.targetPath && !needsTarget}
              <span class="mono">{formatAnchor(plan.targetAnchor)} / {plan.targetPath}</span>
            {:else}
              <span class="warn">{t("需指定目标目录")}</span>
            {/if}
            <button class="quiet sm" onclick={() => (editingTarget = !editingTarget)}>
              {t("更改…")}
            </button>
          </div>
        </div>

        {#if editingTarget || needsTarget}
          <div class="target-edit">
            <div class="target-inputs">
              <label class="select-box">
                <span>{formatAnchor(overrideAnchor)}</span>
                <Icon name="chevron-down" size={12} stroke={1.6} />
                <select bind:value={overrideAnchor} aria-label={t("目标目录")}>
                  {#each ANCHORS.filter(a => !device.windowsNative || (a !== "driveCRoot" && a !== "programFiles")) as a (a)}
                    <option value={a}>{formatAnchor(a)}</option>
                  {/each}
                </select>
              </label>
              <div class="field target-field">
                <input
                  type="text"
                  bind:value={overridePath}
                  placeholder={t("相对路径，如 savedata")}
                  onkeydown={(e) => e.key === "Enter" && void applyManualTarget()}
                />
              </div>
              <button class="quiet sm" onclick={() => void applyManualTarget()} disabled={!overridePath.trim()}>
                {t("应用")}
              </button>
            </div>
            <button class="quiet sm" onclick={() => void pickTargetFolder()}>
              {t("选择文件夹…")}
            </button>
          </div>
        {/if}
      </div>

      {#if plan.entries.length || plan.regFiles.length || (device.windowsNative && plan.packageRegistryKeys.length)}
        <div class="list">
          {#each plan.entries as f (f.sourceRel)}
            {@const blocked = f.skipReason === "blocked_path" || f.skipReason === "target_required"}
            <label class="item" class:dim={!!f.skipReason} title={`${formatAnchor(f.destAnchor)} / ${f.destPath}`}>
              <input
                type="checkbox"
                checked={!!selectedFiles[f.sourceRel]}
                disabled={blocked}
                onchange={(e) => {
                  selectedFiles = { ...selectedFiles, [f.sourceRel]: e.currentTarget.checked };
                }}
              />
              <span class="reg-col">
                <span class="mono ellipsis name">{f.sourceRel}</span>
                {#if f.skipReason}
                  <span class="warn small">{formatSkipReason(f.skipReason)}</span>
                {:else if f.willOverwrite}
                  <span class="muted small">{t("将覆盖现有文件")}</span>
                {/if}
              </span>
              <span class="size">{storageSize(f.size)}</span>
            </label>
          {/each}

          {#if device.windowsNative}
            {#each plan.packageRegistryKeys as key (key)}
              <div class="item"><span class="mono ellipsis name" title={key}>{key}</span><span class="size">{t("注册表")}</span></div>
            {/each}
            {#if plan.regFiles.length}
              <p class="warn small">{t("Windows 只恢复存档包中已获准的游戏注册表项，不执行 .reg 文件。")}</p>
            {/if}
          {/if}
          {#each plan.regFiles as r (r.sourceRel)}
            <label class="item">
              <input
                type="checkbox"
                checked={!device.windowsNative && !(isRemoteSource && asNewSet) && !!selectedRegs[r.sourceRel]}
                disabled={running || device.windowsNative || (isRemoteSource && asNewSet) || r.keys.length === 0}
                onchange={(e) => {
                  selectedRegs = { ...selectedRegs, [r.sourceRel]: e.currentTarget.checked };
                }}
              />
              <span class="reg-col">
                <span class="mono ellipsis name">{r.sourceRel}</span>
                {#if r.rejectedKeys.length}
                  <span class="warn small">{t("已剥离危险注册表键：{0}", r.rejectedKeys.join(", "))}</span>
                {/if}
              </span>
              <span class="size">{t("注册表")}</span>
            </label>
          {/each}
        </div>
      {/if}

      <div class="sec">
        <label class="row check-row">
          <span>{t("导入为新存档集")}</span>
          <input type="checkbox" bind:checked={asNewSet} disabled={running} onchange={() => { confirmedActiveWrite = false; }} />
        </label>
        {#if asNewSet}
          <div class="row">
            <span class="lbl">{t("名称")}</span>
            <div class="field name-field">
              <input type="text" bind:value={newSetName} placeholder={t("导入存档")} />
            </div>
          </div>
          {#if !isRemoteSource}
            <label class="row check-row">
              <span>{t("仅本次游玩，退出后自动还原")}</span>
              <input type="checkbox" bind:checked={revertAfterRun} disabled={running} />
            </label>
          {/if}
        {:else}
          {#if isRemoteSource}
            <label class="row check-row">
              <span>{t("我确认写入当前存档集（导入前会先备份）")}</span>
              <input type="checkbox" bind:checked={confirmedActiveWrite} disabled={running} />
            </label>
          {:else}
            <div class="row">
              <span class="lbl">{t("写入模式")}</span>
              <div class="seg mode-seg" {@attach segGlide}>
                <button class="seg-btn" class:on={mode === "replace"} onclick={() => (mode = "replace")}>{t("替换目录内存档")}</button>
                <button class="seg-btn" class:on={mode === "merge"} onclick={() => (mode = "merge")}>{t("合并写入")}</button>
              </div>
            </div>
          {/if}
        {/if}
      </div>

      <div class="foot">
        <button class="quiet" onclick={close} disabled={running}>{t("取消")}</button>
        <button class="primary" disabled={!canExecute} onclick={() => void submit()}>
          {running ? t("正在导入…") : t("导入")}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .remote-location { overflow-wrap: anywhere; }
  .remote-list {
    display: flex;
    flex-direction: column;
    max-height: 45dvh;
    overflow-y: auto;
  }
  .remote-child {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 10px;
    min-height: 44px;
    text-align: start;
    overflow-wrap: anywhere;
  }
  .remote-child .size { margin-inline-start: auto; }
  .imp {
    display: flex;
    flex-direction: column;
  }
  .imp-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 18px 24px 14px;
    border-bottom: 1px solid var(--line);
  }
  .imp-head {
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .imp-body {
    padding: 18px 24px 24px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .pick-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .err {
    margin: 0;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--field);
    color: var(--danger);
    font-size: 13px;
  }
  .muted {
    margin: 0;
    font-size: 13px;
    color: var(--fg3);
  }
  .sec {
    display: flex;
    flex-direction: column;
  }
  .row {
    min-height: 44px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border-bottom: 1px solid var(--line);
    font-size: 13px;
  }
  .check-row {
    cursor: pointer;
  }
  .lbl {
    color: var(--fg2);
    white-space: nowrap;
  }
  .target-val {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .target-edit {
    padding: 10px 0 12px;
    border-bottom: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: flex-start;
  }
  .target-inputs {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .target-field,
  .name-field {
    height: 32px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--pop);
    transition: border-color var(--motion-fast) ease, box-shadow var(--motion-fast) ease;
  }
  .target-field:focus-within,
  .name-field:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .target-field {
    flex: 1;
    min-width: 0;
  }
  .target-field input,
  .name-field input {
    line-height: 1.4;
    color: var(--fg);
  }
  .select-box {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex: 0 0 auto;
    height: 32px;
    padding: 0 8px 0 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--pop);
    color: var(--fg);
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
    box-sizing: border-box;
    transition: border-color var(--motion-fast) ease, background-color var(--motion-fast) ease;
  }
  .select-box :global(svg) {
    color: var(--fg3);
    flex: 0 0 auto;
  }
  .select-box:hover {
    background: var(--hover);
  }
  .select-box:has(select:focus-visible) {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .select-box select {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .name-field {
    width: min(240px, 62%);
  }
  .name-field input {
    text-align: left;
  }
  .list {
    border-bottom: 1px solid var(--line);
    max-height: 240px;
    overflow: auto;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 0;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
    cursor: pointer;
  }
  .item:last-child {
    border-bottom: 0;
  }
  .item.dim {
    opacity: 0.55;
  }
  .name {
    flex: 1;
    min-width: 0;
    color: var(--fg);
  }
  .reg-col {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .size {
    font-size: 12px;
    color: var(--fg3);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .warn {
    color: var(--danger);
    font-size: 12px;
  }
  .muted.small,
  .warn.small {
    font-size: 11px;
  }
  .mode-seg {
    isolation: isolate;
    display: inline-flex;
    padding: 2px;
    border-radius: 8px;
    background: var(--field);
    gap: 2px;
  }
  .seg-btn {
    all: unset;
    position: relative;
    transition: color var(--motion-base) ease;
    padding: 4px 10px;
    border-radius: 6px;
    font-size: 12px;
    color: var(--fg2);
    cursor: pointer;
  }
  .seg-btn.on {
    color: var(--fg);
    font-weight: 500;
  }
  .seg-btn.on::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    background: var(--pop);
  }
  .quiet.sm {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-sizing: border-box;
    height: 28px;
    padding: 0 10px;
    font-size: 12px;
    white-space: nowrap;
  }
  .target-inputs .quiet.sm {
    height: 32px;
  }
  .foot {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 8px;
    padding-top: 4px;
  }
  .ellipsis {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .seg-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
