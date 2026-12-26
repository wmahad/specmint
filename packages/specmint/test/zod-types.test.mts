import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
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
    Counts:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Counts" }
          - { type: integer, default: 1 }
          - { type: string, default: none }
`;

const check = `
import * as z from "zod";
import { bagSchema, countsSchema, forestSchema, jsonSchema, jsonListSchema } from "./gen/zod.ts";
import type { NestSchemaType, WoodsSchemaType } from "./gen/zod.ts";

type Forest = Forest[];
type Json = string | JsonList;
type JsonList = Json[];
type Bag = Array<Bag | { id?: number } | "a" | "b">;
type Counts = Array<Counts | number | string>;
type IsAny<T> = 0 extends 1 & T ? true : false;

declare const forest: z.infer<typeof forestSchema>;
declare const json: z.infer<typeof jsonSchema>;
declare const jsonList: z.infer<typeof jsonListSchema>;
declare const bag: z.infer<typeof bagSchema>;
declare const counts: z.infer<typeof countsSchema>;
declare const expectedCounts: Counts;
declare const expectedForest: Forest;
declare const expectedJson: Json;
declare const expectedJsonList: JsonList;
declare const expectedBag: Bag;

export const countsIsTyped: IsAny<typeof counts> = false;
export const countsFromSchema: Counts = counts;
export const countsToSchema: typeof counts = expectedCounts;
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
// @ts-expect-error
export const notForest: typeof forest = [1];
// @ts-expect-error
export const woods: WoodsSchemaType = [{ name: 1 }];
// @ts-expect-error
export const nest: NestSchemaType = [{ nest: 1 }];
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

const cases = [
  { name: "with the ts plugin on", plugins: { ts: true, zod: { inferred: true } }, files: ["types.ts", "zod.ts"] },
  { name: "with the ts plugin off", plugins: { zod: { inferred: true } }, files: ["zod.ts"] },
  {
    name: "with coercion on and the ts plugin off",
    plugins: { zod: { inferred: true, coercion: true } },
    files: ["zod.ts"],
  },
  {
    name: "with coercion on and the ts plugin on",
    plugins: { ts: true, zod: { inferred: true, coercion: true } },
    files: ["types.ts", "zod.ts"],
  },
];

function generate(project: string, plugins: object, specFile: string): void {
  mkdirSync(project);
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({ input: specFile, output: { path: "gen" }, plugins }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  for (const file of ["types.ts", "zod.ts"]) {
    const generatedFile = path.join(project, "gen", file);
    if (existsSync(generatedFile)) {
      writeFileSync(generatedFile, readFileSync(generatedFile, "utf8").replace("// @ts-nocheck\n", ""));
    }
  }
}

function typecheck(project: string, files: string[], source: string): void {
  writeFileSync(path.join(project, "check.mts"), source);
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
}

for (const { name, plugins, files } of cases) {
  test(`zod schemas on every kind of ref cycle type-check under tsc --strict ${name}`, () => {
    const project = path.join(dir, name.replaceAll(" ", "-"));
    generate(project, plugins, "../spec.yaml");
    typecheck(project, files, check);
  });
}

const miniCheck = `
import * as z from "zod/mini";
import { forestSchema } from "./gen/zod.ts";

type Forest = Forest[];
declare const forest: z.infer<typeof forestSchema>;
declare const expectedForest: Forest;

export const asMiniType: z.ZodMiniType<Forest> = forestSchema;
export const forestFromSchema: Forest = forest;
export const forestToSchema: typeof forest = expectedForest;
// @ts-expect-error
export const notForest: typeof forest = [1];
`;

const miniSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
`;

for (const ts of [true, false]) {
  test(`a zod/mini schema on a ref cycle is a ZodMiniType and type-checks under tsc --strict with the ts plugin ${ts ? "on" : "off"}`, () => {
    const project = path.join(dir, `mini-${ts}`);
    writeFileSync(path.join(dir, "mini.yaml"), miniSpec);
    generate(project, { ...(ts ? { ts: true } : {}), zod: { importPath: "zod/mini" } }, "../mini.yaml");
    const zod = readFileSync(path.join(project, "gen", "zod.ts"), "utf8");
    assert.match(zod, /export const forestSchema: z\.ZodMiniType<Forest> = /);
    typecheck(project, ts ? ["types.ts", "zod.ts"] : ["zod.ts"], miniCheck);
  });
}

const collisionSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
    Pine:
      type: object
      properties:
        id: { type: integer }
`;

const collisionCheck = `
import * as z from "zod";
import { Forest, Pine } from "./gen/zod.ts";
import type { ForestSchemaType } from "./gen/zod.ts";

type Tree = Tree[];
declare const forest: z.infer<typeof Forest>;
declare const inferred: ForestSchemaType;
declare const expectedTree: Tree;

export const fromSchema: Tree = forest;
export const toSchema: typeof forest = expectedTree;
export const inferredFromSchema: Tree = inferred;
export const pine: z.infer<typeof Pine> = { id: 1 };
`;

for (const ts of [true, false]) {
  test(`schema names that drop the Schema suffix do not collide with the cycle types and type-check under tsc --strict with the ts plugin ${ts ? "on" : "off"}`, () => {
    const project = path.join(dir, `collision-${ts}`);
    writeFileSync(path.join(dir, "collision.yaml"), collisionSpec);
    generate(
      project,
      { ...(ts ? { ts: true } : {}), zod: { inferred: true, naming: { case: "PascalCase", suffix: "" } } },
      "../collision.yaml",
    );
    typecheck(project, ts ? ["types.ts", "zod.ts"] : ["zod.ts"], collisionCheck);
  });
}

const enumSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Color: { type: string, enum: [red, green] }
    Size: { type: integer, enum: [1, 2] }
    Flag: { type: boolean, enum: [true] }
    Maybe: { type: string, enum: [a, b], nullable: true }
    Leaf:
      type: object
      properties:
        color: { $ref: "#/components/schemas/Color" }
    Bag:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Bag" }
          - { $ref: "#/components/schemas/Color" }
          - { $ref: "#/components/schemas/Size" }
          - { $ref: "#/components/schemas/Flag" }
          - { $ref: "#/components/schemas/Maybe" }
          - { $ref: "#/components/schemas/Leaf" }
          - { type: string, enum: [x, y] }
          - { type: integer, enum: [7, 8] }
    Shelf:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Shelf" }
          - { $ref: "#/components/schemas/Maybe" }
`;

const enumCheck = (zod: string) => `
import * as z from "${zod}";
import { bagSchema, shelfSchema } from "./gen/zod.ts";

type Bag = Array<Bag | "red" | "green" | 1 | 2 | true | "a" | "b" | null | { color?: "red" | "green" } | "x" | "y" | 7 | 8>;
type Shelf = Array<Shelf | "a" | "b" | null>;
declare const bag: z.infer<typeof bagSchema>;
declare const shelf: z.infer<typeof shelfSchema>;
declare const expectedBag: Bag;
declare const expectedShelf: Shelf;

export const bagFromSchema: Bag = bag;
export const bagToSchema: typeof bag = expectedBag;
export const shelfFromSchema: Shelf = shelf;
export const shelfToSchema: typeof shelf = expectedShelf;
// @ts-expect-error
export const notBag: typeof bag = ["blue"];
`;

for (const importPath of ["zod", "zod/mini"]) {
  for (const style of ["enum", "asConst", "literal"]) {
    for (const ts of [true, false]) {
      const label = `${importPath} with enum type ${style} and the ts plugin ${ts ? "on" : "off"}`;
      const project = path.join(dir, `enums-${importPath.replace("/", "-")}-${style}-${ts}`);

      test(`a cycle through string, number, boolean and nullable enums type-checks under tsc --strict with ${label}`, () => {
        writeFileSync(path.join(dir, "enums.yaml"), enumSpec);
        generate(
          project,
          { ...(ts ? { ts: { enum: { type: style } } } : {}), zod: { importPath } },
          "../enums.yaml",
        );
        typecheck(project, ts ? ["types.ts", "zod.ts"] : ["zod.ts"], enumCheck(importPath));
      });

      test(`a cycle through enums parses its values with ${label}`, async () => {
        const { bagSchema, shelfSchema } = await import(path.join(project, "gen", "zod.ts"));
        assert.equal(bagSchema.safeParse(["red", 1, true, "a", null, "x", 7, { color: "green" }, ["b"]]).success, true);
        assert.equal(bagSchema.safeParse(["blue"]).success, false);
        assert.equal(shelfSchema.safeParse([null, ["a"]]).success, true);
        assert.equal(shelfSchema.safeParse(["c"]).success, false);
      });
    }
  }
}
