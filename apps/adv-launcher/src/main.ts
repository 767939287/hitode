import { mount } from "svelte";
import "./themes.css";
import "./app.css";
import "./subpages.css";
import "./controls.css";
import "./covers.css";
import { call, inTauri, preview } from "./lib/bridge";

async function start() {
  if (inTauri && import.meta.env.VITE_HITODE_MIGRATION_ROLE === "import") {
    const saved = await call<Record<string, unknown> | null>("migration_preferences", {}, null);
    if (saved) {
      const rows = Object.entries(saved).map(([key, value]) => [key, JSON.stringify(value)] as const);
      for (const [key, value] of rows) {
        if (localStorage.getItem(key) !== null && localStorage.getItem(key) !== value) {
          throw new Error(`Existing settings were not overwritten: ${key}`);
        }
      }
      for (const [key, value] of rows) localStorage.setItem(key, value);
      await call("migration_ack_preferences", {}, null);
    }
  }
  const { default: App } = await import("./App.svelte");
  if (import.meta.env.DEV && preview && !location.hash && new URLSearchParams(location.search).has("game")) {
    const { library } = await import("./lib/library.svelte");
    const { nav } = await import("./lib/nav.svelte");
    nav.go({ name: "game", gameId: library.games[0]!.id });
  }
  const target = document.getElementById("app");
  if (!target) throw new Error("missing #app");
  mount(App, { target });
}

// WebKit only applies :active (the press feedback) on touch once a touch listener exists.
document.addEventListener("touchstart", () => {}, { passive: true });

void start().catch((error: unknown) => {
  const target = document.getElementById("app");
  if (target) target.textContent = String(error);
});
