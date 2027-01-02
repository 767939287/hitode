<script lang="ts">
  import { t } from "../lib/i18n.svelte";
  import type { ImportPick } from "../lib/import-flow.svelte";

  let { pick }: { pick: ImportPick } = $props();
  const disabled = $derived(!pick.canSaveDraft || pick.preparing || pick.adding);
</script>

<div class="queue-actions">
  <button type="button" class="primary" disabled={disabled} onclick={() => void pick.saveDraft(false)}>{t(pick.adding ? "正在添加…" : "添加到游戏库")}</button>
  <button type="button" class="secondary" disabled={pick.draft?.status === "pending" ? disabled : pick.preparing || pick.adding}
    onclick={() => pick.draft?.status === "pending" ? void pick.saveDraft(true) : pick.closeQueue()}>{t("继续添加")}</button>
</div>

<style>
  .queue-actions { display: flex; flex: 1; gap: var(--form-gap); min-width: 0; }
  .queue-actions > button {
    flex: 1;
    min-width: 0;
    min-height: var(--row-height);
    height: auto;
    padding-inline: var(--action-padding);
    border-radius: var(--radius-pill);
    overflow-wrap: anywhere;
  }
</style>
