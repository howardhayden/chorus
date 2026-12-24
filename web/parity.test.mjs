import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { generateScenarioPack } from "../app/scenario-generator.ts";
import {
  advanceNightTo, applyNightChoice, choiceAccess, createNightState, enterNightRoom,
  isNightComplete, isSceneDue, sceneArrivalOffset, validateNightState,
} from "../app/night-engine.ts";
import { createPortableSave, parsePortableSave } from "../app/save-model.ts";
import { OPENING_SEED, reduceNight, trace } from "../app/runtime.ts";
import { initSync, simulate } from "../build/bindings/chorus_wasm.js";

initSync({ module: readFileSync("build/bindings/chorus_wasm_bg.wasm") });
const plain = (object) => JSON.parse(JSON.stringify(object));
const wasm = (request) => JSON.parse(simulate(JSON.stringify(request)));

function play(pack, selector, check = () => {}) {
  let state = createNightState(pack);
  for (const { id } of pack.scenarios) state = enterNightRoom(state, id);
  while (!isNightComplete(state)) {
    const open = pack.scenarios.filter(({ id }) => !state.rooms[id].completed);
    const due = open.filter(({ id }) => isSceneDue(pack, state, id));
    if (!due.length) {
      const next = Math.min(...open.map(({ id }) => sceneArrivalOffset(pack, id, state.rooms[id].sceneIndex)));
      assert.ok(next > state.elapsedMinutes);
      state = advanceNightTo(pack, state, next);
    } else {
      const { id, scenes } = due[selector(due.length)];
      const room = state.rooms[id];
      const scene = scenes[room.sceneIndex];
      const available = scene.choices.filter((choice) => !choiceAccess(choice, room).locked);
      const choice = available.find((c) => c.lastResort) ?? available[selector(available.length)];
      const next = applyNightChoice(pack, state, id, scene.id, choice.id);
      assert.equal(next.turn, state.turn + 1);
      state = next;
    }
    check(state);
  }
  return state;
}

test("complete nights match the reference including receipts, fatigue, support and pulse order", () => {
  for (const seed of [OPENING_SEED, 0, 1, 0xffffffff, 0x80000000, 7, 42, 91, 123, 742, 4096]) {
    const pack = generateScenarioPack(seed);
    let random = seed;
    const expected = play(pack, (max) => ((random = (Math.imul(1664525, random) + 1013904223) >>> 0) % max),
      (state) => {
        if (seed === OPENING_SEED) assert.deepEqual(wasm({ pack, actions: trace(state) }), plain(state));
      });
    const request = { pack, actions: trace(expected) };
    const actual = wasm(request);
    assert.equal(actual.turn, 24);
    assert.deepEqual(actual, plain(expected));
    assert.deepEqual(validateNightState(pack, actual), []);
    const restored = parsePortableSave(createPortableSave(actual)).state;
    assert.deepEqual(wasm({ pack, actions: trace(restored) }), actual);
  }
});

test("browser reducer starts, advances and restores with no untrusted mutable state", async () => {
  const pack = generateScenarioPack(OPENING_SEED);
  const initial = await reduceNight(pack);
  assert.deepEqual(initial, plain(createNightState(pack)));
  const action = { type: "enter", room: pack.scenarios[0].id };
  const entered = await reduceNight(pack, initial, action);
  const advanced = await reduceNight(pack, entered, { type: "advance", minute: 123 });
  assert.deepEqual(advanced, plain(advanceNightTo(pack, entered, 123)));
  entered.rooms[action.room].metrics.trust = -5;
  assert.deepEqual(await reduceNight(pack, entered), wasm({ pack, actions: [action] }));
  await assert.rejects(reduceNight(pack, advanced, { type: "advance", minute: 122 }));
});

test("malformed graphs, impossible actions and out-of-range traces fail in WebAssembly", () => {
  const pack = generateScenarioPack(42);
  const room = pack.scenarios[0];
  const scene = room.scenes[0];
  const choose = { type: "choose", room: room.id, scene: scene.id, choice: scene.choices[0].id };
  const invalid = [
    { pack, actions: [choose] },
    { pack, actions: [{ type: "enter", room: room.id }, { ...choose, scene: "unknown" }] },
    { pack, actions: [{ type: "advance", minute: 1441 }] },
    { pack, actions: Array(97).fill({ type: "enter", room: room.id }) },
    { pack: { ...pack, generatorVersion: 14 }, actions: [] },
    { pack: { ...pack, night: { ...pack.night, links: Array(30).fill(pack.night.links[0]) } }, actions: [] },
  ];
  for (const request of invalid) {
    assert.throws(() => wasm(request));
  }
});
