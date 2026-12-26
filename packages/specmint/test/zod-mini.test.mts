import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const petstore = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "petstore.openapi.yaml");

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      required: [label]
      properties:
        label: { type: string }
    Item:
      type: object
      required: [code, count, ratio, tags]
      properties:
        code: { type: string, minLength: 2, maxLength: 4, pattern: "^[A-Z]+$" }
        count: { type: integer, minimum: 1, maximum: 10 }
        ratio: { type: number, exclusiveMinimum: true, minimum: 0, exclusiveMaximum: true, maximum: 1 }
        tags: { type: array, minItems: 1, maxItems: 2, items: { $ref: "#/components/schemas/Tag" } }
        note: { type: string, nullable: true }
        size: { type: string, default: small }
        maybeTag: { allOf: [{ $ref: "#/components/schemas/Tag" }], nullable: true }
        label: { type: string, maxLength: 3, nullable: true }
        list: { type: array, items: { type: integer }, nullable: true, maxItems: 2 }
        extra: { type: object, additionalProperties: { type: integer } }
        mail: { type: string, format: email, maxLength: 20 }
        id: { type: string, format: uuid }
        level: { type: string, enum: [low, high], nullable: true }
    MaybeTag:
      type: object
      nullable: true
      properties:
        label: { type: string }
    Choice:
      oneOf:
        - $ref: "#/components/schemas/Tag"
        - $ref: "#/components/schemas/MaybeTag"
`;

const check = (zod: string) => `
import * as z from "${zod}";
import type { Item } from "./gen/types.ts";
import { itemSchema } from "./gen/zod.ts";

declare const item: z.infer<typeof itemSchema>;
export const fromSchema: Item = item;
`;

type Schema = { safeParse(value: unknown): { success: boolean; error?: unknown } };

const accepts = (schema: Schema, value: unknown) => {
  const result = schema.safeParse(value);
  assert.equal(result.success, true, `${JSON.stringify(value)}: ${String(result.error)}`);
};

const rejects = (schema: Schema, value: unknown) => {
  assert.equal(schema.safeParse(value).success, false, JSON.stringify(value));
};

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-mini-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
copyFileSync(petstore, path.join(dir, "petstore.yaml"));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

function generate(project: string, input: string, plugins: object): void {
  mkdirSync(project);
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({ input, output: { path: "gen", defaultBanner: false }, plugins }),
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

function typecheck(project: string, files: string[]): void {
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
      ...files,
    ],
    { cwd: project, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

for (const importPath of ["zod", "zod/mini"]) {
  const suffix = importPath.replace("/", "-");

  for (const ts of [true, false]) {
    test(`the petstore spec type-checks under tsc --strict with ${importPath} and the ts plugin ${ts ? "on" : "off"}`, () => {
      const project = path.join(dir, `petstore-${suffix}-${ts}`);
      generate(project, "../petstore.yaml", { ...(ts ? { ts: true } : {}), zod: { importPath } });
      typecheck(project, ts ? ["gen/types.ts", "gen/zod.ts"] : ["gen/zod.ts"]);
    });

    test(`optional, nullable, defaulted and constrained properties type-check under tsc --strict with ${importPath} and the ts plugin ${ts ? "on" : "off"}`, () => {
      const project = path.join(dir, `props-${suffix}-${ts}`);
      generate(project, "../spec.yaml", { ...(ts ? { ts: true } : {}), zod: { importPath } });
      if (ts) {
        writeFileSync(path.join(project, "check.mts"), check(importPath));
        typecheck(project, ["check.mts", "gen/types.ts", "gen/zod.ts"]);
      } else {
        typecheck(project, ["gen/zod.ts"]);
      }
    });
  }

  test(`optional, nullable and constrained properties parse as their types say with ${importPath}`, async () => {
    const { itemSchema, choiceSchema } = await import(path.join(dir, `props-${suffix}-true`, "gen", "zod.ts"));
    const valid = { code: "AB", count: 1, ratio: 0.5, tags: [{ label: "x" }] };

    accepts(itemSchema, valid);
    accepts(itemSchema, {
      ...valid,
      note: null,
      size: "big",
      maybeTag: null,
      label: null,
      list: null,
      extra: { a: 1 },
      mail: "a@b.co",
      id: "8f14e45f-ceea-4672-9f3b-1b5c3a2d4e5f",
      level: null,
    });
    accepts(itemSchema, { ...valid, maybeTag: { label: "y" }, label: "abc", list: [1, 2], level: "low" });
    rejects(itemSchema, { ...valid, code: "A" });
    rejects(itemSchema, { ...valid, code: "ABCDE" });
    rejects(itemSchema, { ...valid, code: "ab" });
    rejects(itemSchema, { ...valid, count: 0 });
    rejects(itemSchema, { ...valid, count: 11 });
    rejects(itemSchema, { ...valid, count: 1.5 });
    rejects(itemSchema, { ...valid, ratio: 0 });
    rejects(itemSchema, { ...valid, ratio: 1 });
    rejects(itemSchema, { ...valid, tags: [] });
    rejects(itemSchema, { ...valid, tags: [{ label: "a" }, { label: "b" }, { label: "c" }] });
    rejects(itemSchema, { ...valid, label: "abcd" });
    rejects(itemSchema, { ...valid, list: [1, 2, 3] });
    rejects(itemSchema, { ...valid, extra: { a: "x" } });
    rejects(itemSchema, { ...valid, mail: "nope" });
    rejects(itemSchema, { ...valid, mail: "aaaaaaaaaaaaaaaaaaaa@b.co" });
    rejects(itemSchema, { ...valid, id: "nope" });
    rejects(itemSchema, { ...valid, level: "mid" });
    rejects(itemSchema, { ...valid, note: 1 });
    rejects(itemSchema, { code: "AB", count: 1, ratio: 0.5 });

    accepts(choiceSchema, { label: "x" });
    accepts(choiceSchema, null);
    accepts(choiceSchema, {});
    rejects(choiceSchema, { label: "x", other: 1 });
  });

  test(`coerced integers keep their checks with ${importPath}`, async () => {
    const project = path.join(dir, `coerce-${suffix}`);
    generate(project, "../spec.yaml", { zod: { importPath, coercion: true } });
    typecheck(project, ["gen/zod.ts"]);
    const { itemSchema } = await import(path.join(project, "gen", "zod.ts"));
    const valid = { code: "AB", count: "3", ratio: "0.5", tags: [{ label: "x" }] };
    accepts(itemSchema, valid);
    rejects(itemSchema, { ...valid, count: "3.5" });
    rejects(itemSchema, { ...valid, count: "11" });
  });
}
