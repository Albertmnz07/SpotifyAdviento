import { cpSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const frontendDir = resolve(scriptDir, "..");
const publicDir = resolve(frontendDir, "public");
const distDir = resolve(frontendDir, "dist");

mkdirSync(distDir, { recursive: true });
cpSync(publicDir, distDir, { recursive: true });
