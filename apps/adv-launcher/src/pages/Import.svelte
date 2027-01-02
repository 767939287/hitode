<script lang="ts">
  import { t } from "../lib/i18n.svelte";
  import Icon from "../components/Icon.svelte";
  import ImportForm from "../components/ImportForm.svelte";
  import ImportQueueBar from "../components/ImportQueueBar.svelte";
  import ImportQueueActions from "../components/ImportQueueActions.svelte";
  import { ImportPick } from "../lib/import-flow.svelte";
  import { nav } from "../lib/nav.svelte";

  const pick = new ImportPick();
  $effect(() => { if (pick.queued) return nav.onBack(() => { pick.closeQueue(); return true; }); });
</script>

<main class="scroll">
  <div class="col theme-panel">
    {#if pick.queued}<ImportQueueBar {pick} />{/if}
    {#if !pick.queued || pick.draft?.status === "pending"}<ImportForm {pick} />{/if}
    <footer>
      {#if pick.queued}
        <button class="icon-btn" type="button" aria-label={t("返回")} title={t("返回")} disabled={pick.adding} onclick={() => pick.closeQueue()}><Icon name="chevron-left" size={16} /></button>
        <ImportQueueActions {pick} />
      {:else}
        <button class="secondary" onclick={() => nav.back()}>{t("取消")}</button>
        <button class="primary" disabled={pick.adding || (!pick.addedId && !pick.canAdd)} onclick={() => void pick.add()}>{pick.addLabel}</button>
      {/if}
    </footer>
  </div>
</main>

<style>
  main { flex: 1; min-height: 0; overflow: auto; }
  .col { max-width: 600px; margin: 0 auto; padding: 44px 32px 0; box-sizing: border-box; }
  footer {
    position: sticky;
    bottom: 0;
    z-index: 1;
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    padding: 20px 0 26px;
    background: var(--bg);
  }
  footer button { height: 44px; border-radius: 99px; }
  :global(:root[data-panels="cards"]) .col {
    margin: 34px auto;
    width: calc(100% - 60px);
    border-radius: var(--dialog-radius);
    padding-top: 30px;
    background-image: linear-gradient(var(--control-fill), transparent 50%);
  }
  :global([data-panels="cards"]) footer { background: var(--panel); }
  @media (min-width: 980px) {
    :global([data-panels="cards"]) .col:has(:global(.artwork)) { max-width: 820px; width: calc(100% - 140px); }
  }
</style>
