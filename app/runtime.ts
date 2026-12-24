import type { GeneratedScenarioPack } from "./scenario-generator.ts";
import type { NightState } from "./night-engine.ts";

export const OPENING_SEED = 0x43484f52;
export type Action =
  | { type: "enter"; room: string }
  | { type: "advance"; minute: number }
  | { type: "choose"; room: string; scene: string; choice: string };

// Only a browser action or the post-hydration warmup loads the bindings.
// wasm-bindgen coalesces concurrent calls and allows a failed fetch to retry.
export async function loadSimulation() {
  const { default: initialize, simulate } = await import("../build/bindings/chorus_wasm.js");
  if (typeof document !== "undefined") {
    // vinext can rewrite import.meta.url to a build-time file URL. Resolve the
    // hashed asset explicitly against the site, including on deep links.
    const { default: asset } = await import("../build/bindings/chorus_wasm_bg.wasm?url");
    await initialize({ module_or_path: new URL(asset, document.baseURI) });
    document.documentElement.dataset.engine = "wasm";
  }
  return simulate;
}

// Room entry is idempotent. It affects choice eligibility and presentation,
// never pulse delivery. Just like a portable save, rebuild from coordinates
// instead of sending mutable room metrics or imported receipts to the engine.
export function trace(state: NightState): Action[] {
  const actions: Action[] = [];
  for (const room of Object.values(state.rooms)) {
    if (room.entered) actions.push({ type: "enter", room: room.scenarioId });
  }
  let elapsed = 0;
  for (const d of state.decisions) {
    const start = d.atMinute - d.minutes;
    if (start !== elapsed) actions.push({ type: "advance", minute: start });
    actions.push({ type: "choose", room: d.sourceScenarioId, scene: d.sourceSceneId, choice: d.choiceId });
    elapsed = d.atMinute;
  }
  if (state.elapsedMinutes !== elapsed) actions.push({ type: "advance", minute: state.elapsedMinutes });
  return actions;
}

export async function reduceNight(
  pack: GeneratedScenarioPack,
  state?: NightState,
  action?: Action,
): Promise<NightState> {
  const actions = state ? trace(state) : [];
  if (action) actions.push(action);
  const simulate = await loadSimulation();
  const next: NightState = JSON.parse(simulate(JSON.stringify({ pack, actions })));
  if (next.seed !== pack.seed || !pack.scenarios.every(({ id }) => next.rooms[id])) {
    throw new Error("Unexpected simulation response");
  }
  return next;
}
