import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const ref = (name: string) => `{ $ref: "#/components/schemas/${name}" }`;
const pets = `[ ${ref("A")}, ${ref("B")} ]`;
const named = "properties: { x: { type: string } }, required: [x]";
const tagged = (first: string) =>
  `discriminator: { propertyName: kind, mapping: { a: "#/components/schemas/${first}", b: "#/components/schemas/B" } }`;

const values = {
  null: null,
  number: 5,
  boolean: true,
  a: { kind: "a" },
  b: { kind: "b" },
  other: { kind: "z" },
  ax: { kind: "a", x: "s" },
  bx: { kind: "b", x: "s" },
};
type Name = keyof typeof values;

const cases: [name: string, schema: string, type: string, accepted: Name[]][] = [
  ["PropertiesOneOf", `{ ${named}, oneOf: ${pets} }`, "(A | B) & { x: string } | null", ["null", "ax", "bx"]],
  ["PropertiesAnyOf", `{ ${named}, anyOf: ${pets} }`, "(A | B) & { x: string } | null", ["null", "ax", "bx"]],
  ["PropertiesNotNull", `{ ${named}, oneOf: [ ${ref("B")} ] }`, "B & { x: string }", ["ax", "bx"]],
  ["PropertiesTyped", `{ type: object, ${named}, oneOf: ${pets} }`, "(NonNullable<A> | B) & { x: string }", ["ax", "bx"]],
  ["Tagged", `{ oneOf: ${pets}, ${tagged("A")} }`, '(A & { kind: "a" }) | (B & { kind: "b" }) | null', ["null", "a", "b"]],
  ["TaggedAnyOf", `{ anyOf: ${pets}, ${tagged("A")} }`, '(A & { kind: "a" }) | (B & { kind: "b" }) | null', ["null", "a", "b", "ax", "bx"]],
  ["TaggedFields", `{ oneOf: [ ${ref("Cat")}, ${ref("Hog")} ], discriminator: { propertyName: kind } }`, '(Cat & { kind: "Cat" }) | (Hog & { kind: "Hog" }) | null', ["null"]],
  ["TaggedOpen", `{ oneOf: [ ${ref("Open")}, ${ref("B")} ], ${tagged("Open")} }`, '(Open & { kind: "a" }) | (B & { kind: "b" }) | null', ["null", "a", "b", "ax"]],
  ["TaggedProperties", `{ ${named}, oneOf: ${pets}, ${tagged("A")} }`, '((A & { kind: "a" }) | (B & { kind: "b" })) & { x: string } | null', ["null", "ax", "bx"]],
  ["PropertiesTwice", `{ ${named}, oneOf: [ { allOf: [ ${ref("A")}, ${ref("A")} ] }, ${ref("B")} ] }`, "(A | B) & { x: string } | null", ["null", "ax", "bx"]],
  ["Scalars", `{ ${named}, oneOf: [ { type: integer }, { type: boolean } ] }`, "number | boolean", ["number", "boolean"]],
  ["Mixed", `{ ${named}, oneOf: [ { type: integer }, ${ref("B")} ] }`, "number | (B & { x: string })", ["number", "ax", "bx"]],
  ["NestedUnion", `{ ${named}, oneOf: [ ${ref("AOrB")}, { type: integer } ] }`, "(AOrB & { x: string }) | number | null", ["null", "number", "ax", "bx"]],
  ["NestedMixed", `{ ${named}, anyOf: [ { oneOf: [ ${ref("B")}, { type: boolean } ] }, { type: integer } ] }`, "(B & { x: string }) | boolean | number", ["number", "boolean", "ax", "bx"]],
  ["MixedNull", `{ ${named}, anyOf: [ { type: integer }, ${ref("A")} ] }`, "number | (A & { x: string }) | null", ["null", "number", "ax", "bx"]],
];

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-union-null-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(
  path.join(dir, "spec.yaml"),
  `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    A: { type: object, nullable: true, required: [kind], properties: { kind: { type: string } } }
    B: { type: object, required: [kind], properties: { kind: { type: string } } }
    AOrB: { oneOf: ${pets} }
    Cat: { type: object, nullable: true, required: [kind, meow], properties: { kind: { type: string }, meow: { type: string } } }
    Hog: { type: object, required: [kind, oink], properties: { kind: { type: string }, oink: { type: string } } }
    Open: { type: object, nullable: true, required: [kind], properties: { kind: { type: string } }, additionalProperties: { type: string } }
${cases.map(([name, schema]) => `    ${name}: ${schema}`).join("\n")}
`,
);

const modes = { zod: {}, mini: { importPath: "zod/mini" } };
for (const [mode, zod] of Object.entries(modes)) {
  const config = path.join(dir, `${mode}.json`);
  writeFileSync(
    config,
    JSON.stringify({
      input: "./spec.yaml",
      output: { path: `./${mode}`, defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: {}, zod, faker: {} },
    }),
  );
  const run = spawnSync(process.execPath, [cli, "-c", config], { cwd: dir, encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.doesNotMatch(run.stderr, /note|warning/);
}

for (const mode of Object.keys(modes)) {
  test(`${mode}: a union keeps exactly the null its schema allows, and its factory fits it`, async () => {
    const load = (file: string) => import(pathToFileURL(path.join(dir, mode, file)).href);
    const schemas = await load("zod.ts");
    const factories = await load("factories.ts");
    for (const [name, , , accepted] of cases) {
      const schema = schemas[`${name[0].toLowerCase()}${name.slice(1)}Schema`];
      const taken = Object.entries(values).filter(([, value]) => schema.safeParse(value).success);
      assert.deepEqual(taken.map(([value]) => value), accepted, name);
      for (let run = 0; run < 25; run += 1) {
        const made = factories[`create${name}`]();
        assert.ok(schema.safeParse(made).success, `${name}: ${JSON.stringify(made)}`);
      }
    }
  });
}

test("the types allow the same null as the schemas", () => {
  const names = ["A", "B", "AOrB", "Cat", "Hog", "Open", ...cases.map(([name]) => name)];
  writeFileSync(
    path.join(dir, "check.ts"),
    [
      `import type { ${names.join(", ")} } from "./zod/types.ts";`,
      "type Fits<X, Y> = [X] extends [Y] ? ([Y] extends [X] ? true : false) : false;",
      ...cases.map(([name, , type]) => `export const check${name}: Fits<${name}, ${type}> = true;`),
    ].join("\n"),
  );
  const files = Object.keys(modes).flatMap((mode) =>
    readdirSync(path.join(dir, mode)).filter((file) => file.endsWith(".ts")).map((file) => path.join(mode, file)),
  );
  const flags = ["--noEmit", "--strict", "--module", "esnext", "--moduleResolution", "bundler", "--target", "es2023", "--lib", "es2023,dom", "--skipLibCheck", "--types", "", "--allowImportingTsExtensions", "--pretty", "false"];
  const run = spawnSync(tsc, [...flags, "check.ts", ...files], { cwd: dir, encoding: "utf8", shell: process.platform === "win32" });
  assert.equal(run.status, 0, run.stdout);
});
