import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
    Json:
      oneOf:
        - { type: string }
        - { $ref: "#/components/schemas/JsonList" }
    JsonList:
      type: array
      items: { $ref: "#/components/schemas/Json" }
    Tree:
      type: object
      required: [name]
      properties:
        name: { type: string }
        woods: { $ref: "#/components/schemas/Woods" }
    Woods:
      type: array
      items: { $ref: "#/components/schemas/Tree" }
    Nest:
      type: array
      items:
        type: object
        properties:
          nest: { $ref: "#/components/schemas/Nest" }
    Bag:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Bag" }
          - { $ref: "#/components/schemas/Leaf" }
          - { type: string, enum: [a, b] }
    Leaf:
      type: object
      properties:
        id: { type: integer }
`;

const check = `
import * as z from "zod";
import { bagSchema, forestSchema, jsonSchema, jsonListSchema } from "./gen/zod.ts";
import type { NestSchemaType, WoodsSchemaType } from "./gen/zod.ts";

type Forest = Forest[];
type Json = string | JsonList;
type JsonList = Json[];
type Bag = Array<Bag | { id?: number } | "a" | "b">;
type IsAny<T> = 0 extends 1 & T ? true : false;

declare const forest: z.infer<typeof forestSchema>;
declare const json: z.infer<typeof jsonSchema>;
declare const jsonList: z.infer<typeof jsonListSchema>;
declare const bag: z.infer<typeof bagSchema>;
declare const expectedForest: Forest;
declare const expectedJson: Json;
declare const expectedJsonList: JsonList;
declare const expectedBag: Bag;

export const forestIsTyped: IsAny<typeof forest> = false;
export const jsonIsTyped: IsAny<typeof json> = false;
export const jsonListIsTyped: IsAny<typeof jsonList> = false;
export const bagIsTyped: IsAny<typeof bag> = false;
export const bagFromSchema: Bag = bag;
export const bagToSchema: typeof bag = expectedBag;
export const forestFromSchema: Forest = forest;
export const forestToSchema: typeof forest = expectedForest;
export const jsonFromSchema: Json = json;
export const jsonToSchema: typeof json = expectedJson;
export const jsonListFromSchema: JsonList = jsonList;
export const jsonListToSchema: typeof jsonList = expectedJsonList;
// @ts-expect-error a forest holds only forests
export const notForest: typeof forest = [1];
// @ts-expect-error name must be a string
export const woods: WoodsSchemaType = [{ name: 1 }];
// @ts-expect-error nest must be a nest
export const nest: NestSchemaType = [{ nest: 1 }];
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

const cases = [
  { name: "with the ts plugin on", plugins: { ts: true, zod: { inferred: true } }, files: ["types.ts", "zod.ts"] },
  { name: "with the ts plugin off", plugins: { zod: { inferred: true } }, files: ["zod.ts"] },
];

for (const { name, plugins, files } of cases) {
  test(`zod schemas on every kind of ref cycle type-check under tsc --strict ${name}`, () => {
    const project = path.join(dir, name.replaceAll(" ", "-"));
    mkdirSync(project);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({ input: "../spec.yaml", output: { path: "gen" }, plugins }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    for (const file of files) {
      const generatedFile = path.join(project, "gen", file);
      writeFileSync(generatedFile, readFileSync(generatedFile, "utf8").replace("// @ts-nocheck\n", ""));
    }
    writeFileSync(path.join(project, "check.mts"), check);
    const result = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "nodenext",
        "--moduleResolution", "nodenext",
        "--target", "es2023",
        "--allowImportingTsExtensions",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        "check.mts",
        ...files.map((file) => path.join("gen", file)),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(result.stdout + result.stderr, "");
    assert.equal(result.status, 0);
  });
}
