import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { compile, type JSONSchema } from "json-schema-to-typescript";

const generated = path.join(path.dirname(path.dirname(fileURLToPath(import.meta.url))), "src", "generated");
const schema = JSON.parse(readFileSync(path.join(generated, "config.schema.json"), "utf8")) as JSONSchema;

const types = await compile(schema, "SpecmintConfig", {
  bannerComment: "",
  additionalProperties: false,
  declareExternallyReferenced: true,
  enableConstEnums: false,
  strictIndexSignatures: true,
  format: true,
});

writeFileSync(path.join(generated, "config.ts"), types);
