import { execFileSync } from "node:child_process";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const target = "wasm32-unknown-unknown";
const args = ["metadata", "--locked", "--format-version", "1", "--no-deps"];
const { target_directory } = JSON.parse(execFileSync("cargo", args, { encoding: "utf8" }));

// Keep host account names and local registry paths out of panic messages in
// the public web build. Encoded flags preserve paths containing spaces.
const existing = process.env.CARGO_ENCODED_RUSTFLAGS?.split("\x1f")
  ?? process.env.RUSTFLAGS?.split(/\s+/).filter(Boolean) ?? [];
const flags = [
  ...existing,
  `--remap-path-prefix=${homedir()}=/home/builder`,
  `--remap-path-prefix=${resolve(process.env.CARGO_HOME ?? join(homedir(), ".cargo"))}=/cargo`,
  `--remap-path-prefix=${process.cwd()}=/chorus`,
];
execFileSync("cargo", ["build", "--locked", "-p", "chorus-wasm", "--target", target, "--release"], {
  stdio: "inherit",
  env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") },
});
execFileSync("wasm-bindgen", [
  "--target", "web", "--out-dir", "build/bindings",
  join(target_directory, target, "release", "chorus_wasm.wasm"),
], { stdio: "inherit" });
