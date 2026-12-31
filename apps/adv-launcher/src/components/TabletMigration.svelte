<script lang="ts">
  import { call } from "../lib/bridge";

  const exporter = import.meta.env.VITE_HITODE_MIGRATION_ROLE === "export";
  const keys = ["adv-launcher.prefs", "adv-launcher.game-settings"];
  let busy = $state(false);
  let ready = $state(false);
  let message = $state("");

  async function run() {
    busy = true;
    message = "";
    try {
      if (ready) {
        await call("migration_exit", {}, null);
      } else if (exporter) {
        const bytes = await call("migration_export_size", {}, 0);
        if (!window.confirm(`预计导出 ${(bytes / 1048576).toFixed(1)} MiB。请保留旧版和迁移文件。继续？`)) return;
        const preferences = Object.fromEntries(keys.flatMap((key) => {
          const raw = localStorage.getItem(key);
          return raw === null ? [] : [[key, JSON.parse(raw)]];
        }));
        if (await call("migration_export", { preferences }, false)) message = "已导出。请在平板版选择此迁移文件。";
      } else {
        if (keys.some((key) => localStorage.getItem(key) !== null)) {
          throw new Error("平板版已保存设置，为避免覆盖，请使用尚未设置的平板版。");
        }
        if (!window.confirm("选择旧版导出的迁移文件。已有文件不会被覆盖；导入后请重新打开平板版。")) return;
        if (await call<number | null>("migration_import", {}, null) !== null) {
          ready = true;
          message = "迁移文件已校验。请退出后重新打开平板版，再核对游戏和存档。";
        }
      }
    } catch (error) {
      message = String(error);
    } finally {
      busy = false;
    }
  }
</script>

<div class="migration">
  <button type="button" class="quiet" disabled={busy} onclick={run}>
    {busy ? "处理中…" : ready ? "退出平板版" : exporter ? "导出迁移文件…" : "导入迁移文件…"}
  </button>
  <small>{exporter ? "一次性迁移到平板版；不会删除旧版数据。" : "请使用尚未配置的平板版。外部目录需重新授权，密码不迁移。"}</small>
  {#if message}<p role="status">{message}</p>{/if}
</div>

<style>
  .migration { display: grid; justify-items: start; gap: 0.4rem; padding: 0.5rem 0; }
  small, p { color: var(--fg2); margin: 0; }
</style>
