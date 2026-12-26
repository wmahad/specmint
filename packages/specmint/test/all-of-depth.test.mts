import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

type Schema = Record<string, unknown>;

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-all-of-depth-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));

const depth = 100;
const ref = (name: string) => ({ $ref: `#/components/schemas/${name}` });
const text = { type: "string" };
const list = { type: "array", items: text };

async function generated(name: string, schemas: Record<string, Schema>, plugins: Schema = { ts: true, zod: true }) {
  const root = path.join(dir, name);
  mkdirSync(root);
  writeFileSync(
    path.join(root, "spec.json"),
    JSON.stringify({ openapi: "3.0.3", info: { title: "t", version: "1" }, paths: {}, components: { schemas } }),
  );
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({ input: "spec.json", output: { path: "gen", defaultBanner: false }, plugins }),
  );
  const run = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8", timeout: 60_000 });
  assert.equal(run.status, 0, `${name}: ${run.signal ?? run.stderr}`);
  return "zod" in plugins ? import(pathToFileURL(path.join(root, "gen", "zod.ts")).href) : undefined;
}

const nested = (levels: number, inner: unknown) => {
  let value = inner;
  for (let at = 0; at < levels; at += 1) value = [value];
  return value;
};
const everyProperty = Object.fromEntries(Array.from({ length: depth + 1 }, (_, at) => [`p${at}`, "x"]));

const shapes: [name: string, first: Schema, next: (below: Schema, at: number) => Schema, accepted: unknown, rejected: unknown[]][] = [
  ["inheritance", { type: "object", required: ["p0"], properties: { p0: text } }, (below, at) => ({ allOf: [below, { type: "object", required: [`p${at}`], properties: { [`p${at}`]: text } }] }), everyProperty, [{ ...everyProperty, p0: 5 }, { ...everyProperty, p100: undefined }]],
  ["described", text, (below) => ({ allOf: [below, { description: "d" }] }), "x", [5]],
  ["min-length", text, (below, at) => ({ allOf: [below, { minLength: at }] }), "x".repeat(100), ["x".repeat(99)]],
  ["max-length", text, (below, at) => ({ allOf: [below, { maxLength: 1000 - at }] }), "x".repeat(900), ["x".repeat(901)]],
  ["twice", text, (below, at) => ({ allOf: [below, below, { minLength: at }] }), "x".repeat(100), ["x".repeat(99)]],
  ["lists", list, (below, at) => ({ allOf: [below, { maxItems: 1000 - at }] }), Array(900).fill("x"), [Array(901).fill("x"), [5]]],
  ["nested-lists", list, (below, at) => ({ type: "array", items: { allOf: [below, { maxItems: at }] } }), nested(100, ["x"]), [nested(100, [5]), nested(100, ["x", "x"]), nested(99, [["x"], ["x"], ["x"]])]],
];

for (const [name, first, next, accepted, rejected] of shapes) {
  test(`${name}: a chain of ${depth} allOf schemas is generated and checked down to its first schema`, async () => {
    const schemas: Record<string, Schema> = { T0: first };
    for (let at = 1; at <= depth; at += 1) schemas[`T${at}`] = next(ref(`T${at - 1}`), at);
    const { t100Schema } = await generated(name, schemas);
    assert.equal(t100Schema.safeParse(accepted).success, true);
    for (const value of rejected) assert.equal(t100Schema.safeParse(value).success, false);
    await generated(`${name}-types`, schemas, { ts: true });
  });
}

test("allOf nested in allOf and plain nested lists are generated in proportion to their depth", async () => {
  let deep: Schema = text;
  let lists: Schema = text;
  for (let at = 1; at <= 50; at += 1) {
    deep = { allOf: [deep, { minLength: at }] };
    lists = { type: "array", maxItems: 1, items: lists };
  }
  const { deepSchema, listsSchema } = await generated("nested", { Deep: deep, Lists: lists });
  assert.equal(deepSchema.safeParse("x".repeat(50)).success, true);
  assert.equal(deepSchema.safeParse("x".repeat(49)).success, false);
  assert.equal(listsSchema.safeParse(nested(50, "x")).success, true);
  assert.equal(listsSchema.safeParse(nested(50, 5)).success, false);
});

test("null is accepted only when every typed allOf member accepts it, in any order", async () => {
  const kinds: Record<string, [schema: Schema, constraint: Schema]> = {
    Text: [text, { minLength: 0 }],
    Whole: [{ type: "integer" }, { minimum: 0 }],
    Letters: [{ type: "string", enum: ["a", "bb"] }, { minLength: 1 }],
    Items: [list, { minItems: 0 }],
    Record: [{ type: "object", properties: { a: text } }, { description: "d" }],
  };
  const schemas: Record<string, Schema> = {};
  const expected: [name: string, nullable: boolean][] = [];
  for (const [kind, [plain, constraint]] of Object.entries(kinds)) {
    schemas[kind] = plain;
    const forms = {
      Wrapped: { nullable: true, allOf: [ref(kind)] },
      Rewrapped: { allOf: [ref(`Wrapped${kind}`)] },
      Direct: { ...plain, nullable: true },
      Listed: { ...plain, type: [plain.type, "null"] },
    };
    for (const [form, schema] of Object.entries(forms)) {
      const name = `${form}${kind}`;
      schemas[name] = schema;
      const own = ref(name);
      const add = (suffix: string, schema: Schema, nullable: boolean) => {
        schemas[`${name}${suffix}`] = schema;
        expected.push([`${name}${suffix}`, nullable]);
      };
      add("Alone", { allOf: [own] }, true);
      add("ThenConstraint", { allOf: [own, constraint] }, true);
      add("AfterConstraint", { allOf: [constraint, own] }, true);
      add("ThenPlain", { allOf: [own, ref(kind)] }, false);
      add("AfterPlain", { allOf: [plain, own] }, false);
      add("ThenNullable", { allOf: [own, { ...plain, nullable: true }] }, true);
      add("Outer", { nullable: true, allOf: [own, ref(kind)] }, true);
    }
  }
  const generatedSchemas = await generated("nullable", schemas);
  for (const [name, nullable] of expected) {
    const schema = generatedSchemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`];
    assert.equal(schema.safeParse(null).success, nullable, name);
  }
  assert.equal(expected.length, 140);
});
