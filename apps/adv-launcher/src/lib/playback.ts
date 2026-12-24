import { SYSTEM_DEFAULTS, TUNING_DEFAULTS, changed, resolveSystem, resolveTuning } from "./advanced";
import { loadGameSetup, GAME_DEFAULTS } from "./fake-settings";
import { fontReplacements } from "./font-setup";
import { resolveGameAudio } from "./game-audio";
import { debugging, prefs, type Scale } from "./prefs.svelte";
import { device } from "./device.svelte";

export function resolveScale(scale: Scale, touch: boolean, phone: boolean): Exclude<Scale, "auto"> {
  return scale === "auto" ? (touch && !phone ? "fill" : "fit") : scale;
}

export function playback(gameId: string, exe?: string) {
  const setup = loadGameSetup(gameId, 932);
  const values = { scale: resolveScale(prefs.scale, device.touch, device.phone), ff: prefs.fastForward, ...GAME_DEFAULTS, ...setup.overrides };
  const audio = resolveGameAudio(setup, { volume: prefs.volume, muted: prefs.muted });
  const fontFamilies = fontReplacements(values, setup.fontMap);
  const tuning = changed(resolveTuning(prefs.tuning, setup.tuning), TUNING_DEFAULTS);
  const system = changed(resolveSystem(prefs.system, setup.system), SYSTEM_DEFAULTS);
  return {
    tuning: debugging.enabled || debugging.damage || Object.keys(tuning).length
      ? { ...tuning, debug: debugging.enabled, damage_overlay: debugging.damage } : undefined,
    system,
    scale: values.scale, customAspect: values.customAspect, customZoom: values.customZoom,
    volume: audio.volume, muted: audio.muted,
    toggle: values.ff === "toggle", pauseInBackground: prefs.pauseInBackground,
    discs: setup.discs, fontFiles: setup.fontFiles.map((file) => file.path), fontFamilies,
    smoothing: values.smooth === "game" ? null : values.smooth === "on",
    ...(exe ? { exe } : {}),
  };
}
