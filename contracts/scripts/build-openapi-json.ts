import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const yamlPath = resolve(root, "openapi.yaml");
const jsonPath = resolve(root, "openapi.json");

const rawYaml = readFileSync(yamlPath, "utf8");
const parsed = Bun.YAML.parse(rawYaml) as Record<string, any>;

writeFileSync(jsonPath, JSON.stringify(parsed, null, 2) + "\n", "utf8");
console.log(
  `Built ${jsonPath} — Paths: ${Object.keys(parsed.paths ?? {}).length}, Schemas: ${Object.keys(parsed.components?.schemas ?? {}).length}`
);
