import { spawn } from "node:child_process";
import { watch } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { copyStaticAssets, publicDir } from "./copy-static.mjs";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const frontendDir = resolve(scriptDir, "..");

copyStaticAssets();

const watcher = watch(publicDir, { recursive: true }, () => {
  copyStaticAssets();
});

const tscBin = resolve(
  frontendDir,
  "node_modules",
  ".bin",
  process.platform === "win32" ? "tsc.cmd" : "tsc",
);

const tsc = spawn(tscBin, ["--watch", "--preserveWatchOutput"], {
  cwd: frontendDir,
  stdio: "inherit",
  shell: process.platform === "win32",
});

function shutdown() {
  watcher.close();
  tsc.kill();
}

process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);

tsc.on("exit", (code) => {
  watcher.close();
  process.exit(code ?? 0);
});
