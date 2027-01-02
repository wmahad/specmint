import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const ref = (name: string) => ({ $ref: `#/components/schemas/${name}` });
const map = (additionalProperties: object, extra = {}) => ({ type: "object", additionalProperties, ...extra });

const deep = { a: { b: {} } };
const cases: [name: string, schema: object, type: string, accepted: unknown[], rejected: unknown[]][] = [
  ["Map", map(ref("Map")), "{ [key: string]: Map }", [{}, deep], [{ a: 1 }, { a: { b: 1 } }]],
  ["A", map(ref("Alias")), "{ [key: string]: B }", [deep, { a: null }], [null, { a: { b: null } }]],
  ["Alias", ref("B"), "B", [null, deep], [1]],
  ["B", map(ref("A"), { nullable: true }), "{ [key: string]: A } | null", [null, deep], [{ a: null }]],
  ["Lists", map({ type: "array", items: ref("Lists") }), "{ [key: string]: Lists[] }", [{ a: [{ b: [] }] }], [deep]],
  ["Json", { oneOf: [{ type: "string" }, { type: "array", items: ref("Json") }, ref("JsonObject")] }, "string | Json[] | JsonObject", ["x", [{ a: ["x"] }]], [1, { a: 1 }]],
  ["JsonObject", map(ref("Json")), "{ [key: string]: Json }", [{ a: { b: "x" } }], ["x", { a: 1 }]],
  ["All", { allOf: [ref("Loose"), map(ref("All"))] }, "Loose & { [key: string]: All }", [deep], [{ a: 1 }]],
  ["Loose", map(map({})), "{ [key: string]: { [key: string]: unknown } }", [{ a: { b: 1 } }], [{ a: 1 }]],
  ["Settings", map(ref("Settings"), { properties: { name: { type: "string" } } }), "{ name?: string; [key: string]: Settings | string | undefined }", [{ name: "x", a: { name: "y" } }], [{ name: 1 }, { a: 1 }]],
  ["Colors", map({ oneOf: [ref("Color"), ref("Colors")] }), "{ [key: string]: 'red' | 'green' | Colors }", [{ a: "red", b: { c: "green" } }], [{ a: "blue" }]],
];

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-recursive-maps-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), '{"type":"module"}');
writeFileSync(
  path.join(dir, "spec.json"),
  JSON.stringify({
    openapi: "3.0.3",
    info: { title: "t", version: "1" },
    paths: {
      "/maps": {
        post: {
          operationId: "postMaps",
          requestBody: { content: { "application/json": { schema: ref("Map") } } },
          responses: { 200: { description: "ok", content: { "application/json": { schema: map(ref("Json")) } } } },
        },
      },
    },
    components: {
      schemas: {
        Color: { type: "string", enum: ["red", "green"] },
        ...Object.fromEntries(cases.map(([name, schema]) => [name, schema])),
      },
    },
  }),
);

function typeCheck(name: string, call: string): void {
  writeFileSync(path.join(dir, name, "call.ts"), call);
  const strict = ["--noEmit", "--strict", "--skipLibCheck", "--allowImportingTsExtensions"];
  const esm = ["--target", "es2022", "--lib", "es2022,esnext,dom,dom.iterable", "--module", "esnext", "--moduleResolution", "bundler"];
  const checked = spawnSync(tsc, [...strict, ...esm, path.join(name, "call.ts")], {
    cwd: dir,
    encoding: "utf8",
    shell: process.platform === "win32",
  });
  assert.equal(checked.status, 0, checked.stdout || checked.stderr);
}

const equal = "type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;\n";
const both = (left: string, right: string) => `[${left}] extends [${right}] ? ([${right}] extends [${left}] ? true : false) : false`;
const isAny = "type IsAny<T> = 0 extends 1 & T ? true : false;\n";
const schemaName = (name: string) => `${name[0].toLowerCase()}${name.slice(1)}Schema`;

const variants: [name: string, plugins: Record<string, unknown>][] = [
  ["types", { ts: true, client: true, zod: true, faker: true }],
  ["interfaces", { ts: { syntaxType: "interface", arrayType: "generic" }, client: true, zod: true, faker: true }],
  ["inline", { ts: { operations: "inline", enum: { type: "literal" } }, client: { validator: "zod" }, zod: true, faker: true }],
  ["enums", { ts: { enum: { type: "enum" } }, zod: true, faker: true }],
  ["zod-only", { zod: true }],
  ["mini", { ts: true, zod: { mini: true } }],
];

for (const [name, plugins] of variants) {
  test(`maps whose values lead back to them type-check and parse (${name})`, async () => {
    mkdirSync(path.join(dir, name));
    const config = path.join(dir, name, "specmint.config.json");
    writeFileSync(config, JSON.stringify({ input: "../spec.json", output: { path: "gen", extension: { ".ts": ".ts" } }, plugins }));
    const generated = spawnSync(process.execPath, [cli, "--config", config], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);

    const expected = name === "enums" ? cases.filter(([type]) => type !== "Colors") : cases;
    const declared = expected.map(([type, , text]) => `type ${type} = ${text};`).join("\n");
    const lines = expected.flatMap(([type], at) => [
      ...(plugins.ts && name !== "interfaces" ? [`export const type${at}: Equal<generated.${type}, ${type}> = true;`] : []),
      `export const any${at}: IsAny<z.infer<typeof zod.${schemaName(type)}>> = false;`,
      `export const same${at}: ${both(`z.infer<typeof zod.${schemaName(type)}>`, type)} = true;`,
    ]);
    const imports = ['import type * as z from "zod";', 'import * as zod from "./gen/zod.ts";'];
    if (plugins.ts) imports.push('import type * as generated from "./gen/types.ts";');
    if (plugins.faker) imports.push('import "./gen/factories.ts";');
    if (plugins.client) imports.push('import "./gen/clients/postMaps.ts";');
    typeCheck(name, `${imports.join("\n")}\n${equal}${isAny}${declared}\n${lines.join("\n")}\n`);

    const at = (file: string) => pathToFileURL(path.join(dir, name, "gen", file)).href;
    const schemas = await import(at("zod.ts"));
    for (const [type, , , accepted, rejected] of cases) {
      for (const value of accepted) assert.deepEqual(schemas[schemaName(type)].parse(value), value, type);
      for (const value of rejected) assert.equal(schemas[schemaName(type)].safeParse(value).success, false, `${type} ${JSON.stringify(value)}`);
    }
    if (plugins.faker && name !== "enums") {
      const factories = await import(at("factories.ts"));
      for (const [type] of cases) assert.ok(schemas[schemaName(type)].safeParse(factories[`create${type}`]()).success, type);
    }
  });
}
