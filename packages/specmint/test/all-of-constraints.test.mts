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

const cases: [name: string, schema: string, accepted: unknown[], rejected: unknown[]][] = [
  ["Minimum", "{ allOf: [ { type: integer }, { minimum: 1 } ] }", [1, 5], [0, "x"]],
  ["MinLength", "{ allOf: [ { type: string }, { minLength: 2 } ] }", ["ab"], ["a", null]],
  ["Pattern", '{ allOf: [ { type: string }, { pattern: "^a" }, { pattern: "b$" } ] }', ["ab", "a-b"], ["a", "b"]],
  ["Described", "{ allOf: [ { type: integer }, { description: hi } ] }", [5], ["x"]],
  ["Empty", "{ allOf: [ { type: string }, {} ] }", ["x"], [null]],
  ["Named", '{ allOf: [ { $ref: "#/components/schemas/Count" }, { minimum: 1 } ] }', [1, 9], [0, 11]],
  ["Beside", "{ type: integer, allOf: [ { minimum: 1 } ] }", [1], [0]],
  ["BesideNamed", '{ minimum: 3, allOf: [ { $ref: "#/components/schemas/Count" } ] }', [3], [1, 11]],
  ["Listed", "{ allOf: [ { type: array, items: { type: integer } }, { minItems: 1 } ] }", [[1]], [[]]],
  ["Chosen", "{ allOf: [ { type: integer }, { enum: [1, 2, 9] }, { maximum: 5 } ] }", [1, 2], [9, 3]],
  ["Documented", '{ allOf: [ { $ref: "#/components/schemas/Pet" }, { description: hi } ] }', [{ name: "a" }], [{}, 5]],
  ["Email", "{ allOf: [ { type: string }, { format: email } ] }", ["a@b.co"], ["ab", 5]],
  ["NamedEmail", '{ allOf: [ { $ref: "#/components/schemas/Text" }, { format: email } ] }', ["a@b.co"], ["ab"]],
  ["TwoFormats", "{ allOf: [ { type: integer, format: int32 }, { type: integer, format: int64 }, { minimum: 10 } ] }", [12], [1]],
  ["Tree", '{ type: array, items: { allOf: [ { $ref: "#/components/schemas/Tree" }, { maxItems: 2 } ] } }', [[], [[], []]], [[5], 5]],
  ["NoneAllowed", "{ allOf: [ { type: integer, maximum: 4, exclusiveMaximum: true }, { minimum: 1, exclusiveMinimum: true }, { enum: [7, 0, 1.5] } ] }", [], [0, 1.5, 2, 7]],
  ["NoneLong", "{ allOf: [ { enum: [a, b] }, { minLength: 9 } ] }", [], ["a", "aaaaaaaaa"]],
  ["Fraction", "{ allOf: [ { type: integer, minimum: 2.5 }, { type: integer } ] }", [3], [2, 3.5]],
  ["Anything", "{ description: hi }", [5, "x", null, {}, [1]], []],
  ["IntegerStep", "{ type: integer, multipleOf: 3 }", [0, 3, -6], [1, 4]],
  ["NumberStep", "{ type: number, multipleOf: 0.01 }", [0.07, 1.15, 3], [0.005]],
  ["HalfStep", "{ type: integer, multipleOf: 1.5 }", [3, 6], [1, 2]],
  ["FractionalMinimum", "{ type: integer, minimum: 2.5 }", [3, 4], [2, 2.5]],
  ["FractionalMaximum", "{ type: integer, maximum: 7.5 }", [7], [8]],
  ["Unsigned", "{ type: integer, format: uint64, minimum: 0, maximum: 18446744073709551615 }", [0, 9], [-1]],
];

const typeLists: typeof cases = [
  ["Several", '{ type: [string, integer, "null"], minLength: 2, minimum: 5 }', ["ab", 5, null], ["a", 4]],
  ["OnlyNulls", '{ type: array, items: { type: ["null"] } }', [[], [null]], [[1], ["x"]]],
  ["Mixed", "{ type: [object, array], properties: { name: { type: string } }, items: { type: string }, maxItems: 2 }", [{ name: "a" }, ["a"]], [["a", "b", "c"], 5]],
  ["ListedNull", '{ allOf: [ { type: [string, "null"] }, { minLength: 2 } ] }', ["ab", null], ["a"]],
  ["OnlyNull", '{ allOf: [ { type: ["null"] }, { description: hi } ] }', [null], [5, "x"]],
  ["SeveralBeside", "{ type: [string, integer], allOf: [ { minLength: 2 }, { minimum: 5 }, { description: hi } ] }", ["ab", 5], ["a", 4]],
  ["SeveralDescribed", "{ allOf: [ { type: [string, integer], minLength: 2, minimum: 5 }, { description: hi } ] }", ["ab", 5], ["a", 4]],
];
cases.push(...typeLists);

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Count: { type: integer, maximum: 10 }
    Text: { type: string }
    Pet: { type: object, required: [name], properties: { name: { type: string } } }
${cases.map(([name, schema]) => `    ${name}: ${schema}`).join("\n")}
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-all-of-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(path.join(dir, "spec.yaml"), spec);

const modes = {
  zod: {},
  mini: { mini: true },
  coerced: { coercion: true },
  "mini-coerced": { mini: true, coercion: true },
  compiled: { compile: { strict: true } },
  "mini-compiled": { mini: true, compile: { strict: true } },
  "coerced-compiled": { coercion: true, compile: { strict: true } },
};

for (const [mode, zod] of Object.entries(modes)) {
  test(`${mode}: allOf members that only constrain, document or say nothing are applied or left out, and type lists check each type`, async () => {
    const root = path.join(dir, mode);
    mkdirSync(root);
    writeFileSync(
      path.join(root, "specmint.config.json"),
      JSON.stringify({
        input: "../spec.yaml",
        output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
        plugins: { ts: true, faker: true, zod },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    const checked = spawnSync(
      tsc,
      ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", "gen/types.ts", "gen/zod.ts", "gen/factories.ts"],
      { cwd: root, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    const schemas = await import(pathToFileURL(path.join(root, "gen", "zod.ts")).href);
    const factories = await import(pathToFileURL(path.join(root, "gen", "factories.ts")).href);
    const coerces = "coercion" in zod;
    for (const [name, , accepted, rejected] of cases) {
      const schema = schemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`];
      for (const value of accepted) {
        assert.equal(schema.safeParse(value).success, true, `${name} accepts ${JSON.stringify(value)}`);
      }
      for (const value of rejected.filter((value) => !(coerces && value === null))) {
        assert.equal(schema.safeParse(value).success, false, `${name} rejects ${JSON.stringify(value)}`);
      }
      if (["Minimum", "Described", "Empty", "Email", "NamedEmail", "Beside", "BesideNamed", "Chosen", "Documented"].includes(name)) {
        assert.equal(schema.safeParse(factories[`create${name}`]()).success, true, `create${name}`);
      }
    }
  });
}

test("factories for integers mapped to bigint keep to multipleOf and negative limits", async () => {
  const bigints = {
    Step: "multipleOf: 3",
    Narrow: "multipleOf: 7, minimum: 10, maximum: 14",
    Exclusive: "multipleOf: 5, minimum: 10, exclusiveMinimum: true, maximum: 15",
    Negative: "multipleOf: 4, maximum: -3",
    Large: "multipleOf: 5000000",
    Below: "maximum: -3",
  };
  const schemas = Object.entries(bigints).map(([name, limits]) => `    ${name}: { type: integer, format: int64, ${limits} }`);
  writeFileSync(
    path.join(dir, "bigint.yaml"),
    `openapi: 3.0.3\ninfo: { title: t, version: "1" }\npaths: {}\ncomponents:\n  schemas:\n${schemas.join("\n")}\n`,
  );
  writeFileSync(
    path.join(dir, "bigint.json"),
    JSON.stringify({
      input: "./bigint.yaml",
      adapter: { integerType: "bigint" },
      output: { path: "./bigint", extension: { ".ts": ".ts" } },
      plugins: { ts: {}, zod: {}, faker: {} },
    }),
  );
  const run = spawnSync(process.execPath, [cli, "-c", "bigint.json"], { cwd: dir, encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  const load = (file: string) => import(pathToFileURL(path.join(dir, "bigint", file)).href);
  const [zod, factories] = [await load("zod.ts"), await load("factories.ts")];
  for (const name of Object.keys(bigints)) {
    for (let made = 0; made < 50; made += 1) {
      const value = factories[`create${name}`]();
      assert.ok(zod[`${name.toLowerCase()}Schema`].safeParse(value).success, `${name}: ${value}`);
    }
  }
});
