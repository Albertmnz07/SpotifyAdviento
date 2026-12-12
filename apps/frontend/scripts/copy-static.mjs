import { cpSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptPath = fileURLToPath(import.meta.url);
const scriptDir = dirname(scriptPath);
const frontendDir = resolve(scriptDir, "..");
export const publicDir = resolve(frontendDir, "public");
const distDir = resolve(frontendDir, "dist");

export function copyStaticAssets() {
  mkdirSync(distDir, { recursive: true });
  cpSync(publicDir, distDir, { recursive: true });
}

const isMain =
  process.argv[1] !== undefined &&
  (process.platform === "win32"
    ? resolve(process.argv[1]).toLowerCase() === scriptPath.toLowerCase()
    : resolve(process.argv[1]) === scriptPath);

if (isMain) {
  copyStaticAssets();
}
