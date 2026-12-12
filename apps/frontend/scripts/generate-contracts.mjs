import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { compileFromFile } from "json-schema-to-typescript";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const frontendDir = resolve(scriptDir, "..");
const repoRoot = resolve(frontendDir, "..", "..");
const schemaPath = resolve(repoRoot, "apps", "contracts", "api.schema.json");
const outputPath = resolve(frontendDir, "src", "contracts", "api.ts");
const checkOnly = process.argv.includes("--check");

function normalizeLineEndings(text) {
  return `${text.replaceAll("\r\n", "\n").trimEnd()}\n`;
}

const raw = await compileFromFile(schemaPath, {
  unreachableDefinitions: true,
  additionalProperties: false,
  ignoreMinAndMaxItems: true,
  bannerComment:
    "/* eslint-disable */\n// This file is auto-generated from apps/contracts/api.schema.json.\n// Do not edit directly; run `mise run contracts:generate` instead.",
  style: {
    printWidth: 100,
    semi: true,
    singleQuote: false,
    trailingComma: "all",
  },
});

const generated = normalizeLineEndings(raw);

if (checkOnly) {
  if (!existsSync(outputPath)) {
    console.error(
      `Generated contract file is missing: ${outputPath}. Run \`mise run contracts:generate\`.`,
    );
    process.exit(1);
  }

  const committed = normalizeLineEndings(readFileSync(outputPath, "utf8"));
  if (committed !== generated) {
    console.error(
      `Generated contract types are stale (${outputPath}). Run \`mise run contracts:generate\`.`,
    );
    process.exit(1);
  }

  console.log("Generated TypeScript contracts are up to date.");
  process.exit(0);
}

mkdirSync(dirname(outputPath), { recursive: true });
writeFileSync(outputPath, generated, "utf8");
console.log(`Generated TypeScript contracts at ${outputPath}`);
