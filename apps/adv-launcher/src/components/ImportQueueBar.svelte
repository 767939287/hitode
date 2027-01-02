<script lang="ts">
  import { t } from "../lib/i18n.svelte";
  import { networkImport, type ImportPick } from "../lib/import-flow.svelte";
  import Icon from "./Icon.svelte";

  let { pick }: { pick: ImportPick } = $props();
  const index = $derived(networkImport.index);
  const count = $derived(networkImport.queue.length);
  const busy = $derived(pick.adding || pick.preparing);
</script>

{#if pick.draft}
  <div class="queue" role="group" aria-label={t("导入队列")}>
    <button type="button" class="icon-btn" aria-label={t("上一个")} title={t("上一个")} disabled={busy || index <= 0} onclick={() => void pick.selectDraft(index - 1)}><Icon name="chevron-left" size={16} /></button>
    <span class="position" role="status">{index + 1} / {count}</span>
    <button type="button" class="icon-btn" aria-label={t("下一个")} title={t("下一个")} disabled={busy || index >= count - 1} onclick={() => void pick.selectDraft(index + 1)}><Icon name="chevron-right" size={16} /></button>
    <span class="status">{t(pick.draft.status === "saved" ? "已添加" : pick.draft.status === "skipped" ? "已跳过" : "待导入")}</span>
    {#if pick.draft.status === "pending"}
      <button type="button" class="quiet" disabled={busy} onclick={() => pick.skipDraft()}>{t("跳过此项")}</button>
    {/if}
  </div>
  {#if pick.draft.status !== "pending"}
    <p class="folder">{pick.draft.path}</p>
    {#if pick.draft.linkError}<p class="error" role="alert">{pick.draft.linkError}</p>{/if}
  {/if}
{/if}

<style>
  .queue { display: flex; align-items: center; flex-wrap: wrap; gap: var(--form-gap); border-bottom: 1px solid var(--line); margin-bottom: var(--form-gap); }
  .position { font-variant-numeric: tabular-nums; white-space: nowrap; }
  .status, .folder { color: var(--fg3); font-size: var(--text-caption); }
  .folder { overflow-wrap: anywhere; }
  .error { color: var(--danger); overflow-wrap: anywhere; }
</style>
