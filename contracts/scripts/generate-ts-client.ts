import { execSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";

/**
 * Generates strongly-typed TypeScript API schema definitions from contracts/openapi.json
 * into contracts/generated/api-types.d.ts for verification or frontend handoff.
 *
 * Usage:
 *   bun run --cwd contracts generate:types
 */
const root = resolve(import.meta.dir, "..");
const specPath = resolve(root, "openapi.json");
const outDir = resolve(root, "generated");
const outFile = resolve(outDir, "api-types.d.ts");

if (!existsSync(specPath)) {
  console.error(`Missing OpenAPI spec at ${specPath}`);
  process.exit(1);
}

if (!existsSync(outDir)) {
  mkdirSync(outDir, { recursive: true });
}

execSync(`bunx openapi-typescript "${specPath}" -o "${outFile}"`, {
  stdio: "inherit",
});

console.log(`Generated TypeScript OpenAPI types at ${outFile}`);
