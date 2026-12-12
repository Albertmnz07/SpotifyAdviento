import { spawn } from "node:child_process";
import { cpSync, mkdirSync, watch } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const frontendDir = resolve(scriptDir, "..");
const publicDir = resolve(frontendDir, "public");
const distDir = resolve(frontendDir, "dist");

function syncStaticAssets() {
  mkdirSync(distDir, { recursive: true });
  cpSync(publicDir, distDir, { recursive: true });
}

syncStaticAssets();

const watcher = watch(publicDir, { recursive: true }, () => {
  syncStaticAssets();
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
