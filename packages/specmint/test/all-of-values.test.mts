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
const ref = (name: string) => `{ $ref: "#/components/schemas/${name}" }`;

const components = `
    Int32: { type: integer, format: int32 }
    Int64: { type: integer, format: int64 }
    Id: { type: string, format: uuid }
    Mail: { type: string, format: email }
    Text: { type: string }
    MaybeInt32: { type: integer, format: int32, nullable: true }
    MaybeInt64: { type: integer, format: int64, nullable: true }
    MaybeId: { type: string, format: uuid, nullable: true }
    MaybeMail: { type: string, format: email, nullable: true }
    Kind: { type: string, enum: [cat, dog, cow] }
    Farm: { type: string, enum: [cow, pig] }
    Level: { type: integer, enum: [1, 2, 3] }
    Ids: { type: array, items: { type: string } }
    Uuids: { type: array, items: { type: string, format: uuid } }
    Kinds: { type: array, items: ${ref("Kind")} }
    Farms: { type: array, items: ${ref("Farm")} }
    Mails: { type: array, items: { type: string, format: email } }
    Pet: { type: object, required: [name], properties: { name: { type: string } } }
    Tagged: { type: object, required: [tag], properties: { tag: { type: integer } } }
    Pets: { type: array, items: ${ref("Pet")} }
    TaggedList: { type: array, items: ${ref("Tagged")} }
    Tree: { type: array, items: ${ref("Tree")} }
    Grove: { type: array, items: ${ref("Tree")} }
    Forest: { type: array, items: ${ref("Woods")} }
    Woods: { type: array, items: ${ref("Forest")} }
    Person: { type: object, required: [friends], properties: { friends: { allOf: [ { type: array, items: ${ref("Person")} }, { type: array, items: ${ref("Person")} } ] } } }
    TextOrPet: { oneOf: [ ${ref("Text")}, ${ref("Pet")} ] }
    IdOrInt: { oneOf: [ ${ref("Id")}, ${ref("Int32")} ] }
    Alias: ${ref("Int64")}
    NestedInt: { allOf: [ ${ref("Int32")}, ${ref("Alias")} ] }
`;

const whole = (value: unknown) => Number.isInteger(value);
const text = (value: unknown) => typeof value === "string";
const list = (item: (value: unknown) => boolean) => (value: unknown) =>
  Array.isArray(value) && value.length > 0 && value.every(item);
const record = (...keys: string[]) => (value: unknown) =>
  typeof value === "object" && value !== null && keys.every((key) => key in value);

const shown = (value: unknown) => (value instanceof Error ? String(value) : JSON.stringify(value));
const attempt = (make: () => unknown) => {
  try {
    return make();
  } catch (error) {
    return error;
  }
};

type Case = [name: string, members: string[], fits: (value: unknown) => boolean];

const satisfiable: Case[] = [
  ["Integers", [ref("Int32"), ref("Int64")], whole],
  ["InlineIntegers", ["{ type: integer, format: int32 }", "{ type: integer, format: int64 }"], whole],
  ["WholeNumber", ["{ type: number }", "{ type: integer }"], whole],
  ["Floats", ["{ type: number, format: float }", "{ type: number, format: double }"], (value) => typeof value === "number"],
  ["Bounded", ["{ type: integer, minimum: 20, maximum: 90 }", "{ type: integer, minimum: 5, maximum: 22 }"], (value) => whole(value) && Number(value) >= 20 && Number(value) <= 22],
  ["Exclusive", ["{ type: integer, minimum: 4, exclusiveMinimum: true }", "{ type: integer, minimum: 4, maximum: 5 }"], (value) => value === 5],
  ["Multiples", ["{ type: integer, multipleOf: 4 }", "{ type: integer, multipleOf: 6 }"], (value) => Number(value) % 12 === 0],
  ["Fractions", ["{ type: number, multipleOf: 0.1 }", "{ type: number, multipleOf: 0.25 }"], (value) => Number(value) % 0.5 === 0],
  ["Booleans", ["{ type: boolean }", "{ type: boolean }"], (value) => typeof value === "boolean"],
  ["TextId", [ref("Text"), ref("Id")], text],
  ["Lengths", ["{ type: string, minLength: 3 }", "{ type: string, maxLength: 4 }"], (value) => text(value) && [3, 4].includes(String(value).length)],
  ["Patterned", ['{ type: string, pattern: "^[a-c]{3}$" }', "{ type: string, minLength: 2 }"], (value) => /^[a-c]{3}$/.test(String(value))],
  ["SharedKind", [ref("Kind"), ref("Farm")], (value) => value === "cow"],
  ["TextKind", [ref("Text"), ref("Kind")], (value) => ["cat", "dog", "cow"].includes(String(value))],
  ["InlineKind", ["{ type: string, enum: [a, bb, c] }", "{ type: string, minLength: 2 }"], (value) => value === "bb"],
  ["TopLevel", [ref("Level"), "{ type: integer, minimum: 3 }"], (value) => value === 3],
  ["NullableIntegers", [ref("MaybeInt32"), ref("MaybeInt64")], whole],
  ["HalfNullable", [ref("MaybeInt32"), ref("Int64")], whole],
  ["OnlyNullFits", [ref("MaybeId"), ref("MaybeMail")], (value) => value === null],
  ["Lists", [ref("Ids"), ref("Uuids")], list(text)],
  ["KindLists", [ref("Kinds"), ref("Farms")], list((value) => value === "cow")],
  ["ObjectLists", [ref("Pets"), ref("TaggedList")], list(record("name", "tag"))],
  ["EmptyList", [ref("Uuids"), ref("Mails")], (value) => Array.isArray(value) && value.length === 0],
  ["TreeList", [ref("Tree"), ref("Grove")], Array.isArray],
  ["Nested", [ref("NestedInt"), "{ type: integer, maximum: 3 }"], (value) => whole(value) && Number(value) <= 3],
  ["UnionText", [ref("IdOrInt"), ref("Text")], text],
  ["UnionPet", [ref("TextOrPet"), ref("Tagged")], record("name", "tag")],
  ["Objects", [ref("Pet"), ref("Tagged")], record("name", "tag")],
];

const contradictory: Case[] = [
  ["IdMail", [ref("Id"), ref("Mail")], text],
  ["TextInteger", [ref("Text"), ref("Int32")], text],
  ["NoLevel", [ref("Level"), "{ type: integer, minimum: 9 }"], (value) => [1, 2, 3].includes(Number(value))],
  ["PetText", [ref("Pet"), ref("Text")], record("name")],
  ["ListInteger", [ref("Ids"), ref("Int32")], list(text)],
  ["NoItem", ["{ type: array, minItems: 1, items: { type: string, format: uuid } }", ref("Mails")], Array.isArray],
];

const contradictoryLimits: Case[] = [
  ["NoRange", ["{ type: integer, minimum: 9 }", "{ type: integer, maximum: 3 }"], whole],
  ["NoLength", ["{ type: string, minLength: 9 }", "{ type: string, maxLength: 3 }"], text],
  ["TwoPatterns", ['{ type: string, pattern: "^a" }', '{ type: string, pattern: "b$" }'], text],
];

const cases = [...satisfiable, ...contradictory, ...contradictoryLimits];
const holder = `
    Holder:
      type: object
      required: [${cases.map(([name]) => name).join(", ")}]
      properties:
${cases.map(([name, members]) => `        ${name}: { allOf: [ ${members.join(", ")} ] }`).join("\n")}
`;
const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:${components}${cases.map(([name, members]) => `    ${name}: { allOf: [ ${members.join(", ")} ] }`).join("\n")}${holder}`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-all-of-values-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(path.join(dir, "spec.yaml"), spec);

const setups: Record<string, Record<string, unknown>> = {
  inferred: { plugins: { ts: true, zod: true, faker: true } },
  schema: { plugins: { ts: { enum: { type: "literal" } }, zod: true, faker: { typeMode: "schema" } } },
  enum: { plugins: { ts: { enum: { type: "enum" } }, zod: true, faker: true } },
  mapped: { adapter: { integerType: "bigint", dateType: "date" }, plugins: { ts: true, faker: true } },
};

for (const [mode, config] of Object.entries(setups)) {
  test(`${mode}: the factory of an allOf returns a value that fits every member`, async () => {
    const root = path.join(dir, mode);
    mkdirSync(root);
    writeFileSync(
      path.join(root, "specmint.config.json"),
      JSON.stringify({
        input: "../spec.yaml",
        output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
        ...config,
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    const reported = [...generated.stderr.matchAll(/^warning: components\.schemas\.(\S+) has allOf members that no generated value fits together/gm)].map(([, name]) => name).filter((name) => !contradictoryLimits.some(([limits]) => name?.endsWith(limits)));
    assert.deepEqual(reported.sort(), contradictory.flatMap(([name]) => [name, `Holder.properties.${name}`]).sort());
    assert.match(generated.stderr, /components\.schemas\.IdMail has .* \(a string of format `uuid` and a string of format `email`\), so its factory values fit only some of them/);
    const failures = typeErrors(root, ["types", "factories", ...(mode === "mapped" ? [] : ["zod"])]);
    if (mode !== "mapped") {
      const factories = await import(pathToFileURL(path.join(root, "gen", "factories.ts")).href);
      const schemas = await import(pathToFileURL(path.join(root, "gen", "zod.ts")).href);
      for (const [name, , fits] of cases) {
        for (let run = 0; run < 5; run += 1) {
          for (const make of [factories[`create${name}`], () => factories.createHolder()[name]]) {
            const value = attempt(make);
            if (!fits(value)) failures.push(`${name}: ${shown(value)}`);
            else if (satisfiable.some(([known]) => known === name)) {
              const parsed = schemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`].safeParse(value);
              if (!parsed.success) failures.push(`${name}: zod rejects ${shown(value)}`);
            }
          }
        }
      }
    }
    assert.deepEqual([...new Set(failures)], []);
    if (mode !== "mapped") {
      const { createForest, createIntegers, createNullableIntegers, createLists, createPerson, createTree, createWoods } = await import(
        pathToFileURL(path.join(root, "gen", "factories.ts")).href
      );
      assert.deepEqual([createTree(), createForest(), createWoods()], [[], [], []]);
      assert.deepEqual(createPerson(), { friends: [] });
      assert.equal(createIntegers(5), 5);
      assert.equal(createNullableIntegers(null), null);
      assert.deepEqual(createLists(["a"]), ["a"]);
    }
  });
}

const kinds: [name: string, schema: string, fits: (value: unknown) => boolean][] = [
  ["Text", "{ type: string, minLength: 2 }", text],
  ["Integer", "{ type: integer }", whole],
  ["Number", "{ type: number }", (value) => typeof value === "number"],
  ["Flag", "{ type: boolean }", (value) => typeof value === "boolean"],
  ["List", "{ type: array, items: { type: string } }", list(text)],
  ["Choice", "{ type: string, enum: [bb, dog] }", (value) => value === "bb" || value === "dog"],
  ["Either", "{ oneOf: [ { type: string }, { type: integer } ] }", (value) => text(value) || whole(value)],
];
const anObject = (value: unknown) => typeof value === "object" && value !== null && !Array.isArray(value);
const quiet = [
  "{}",
  "{ description: d }",
  "{ title: t }",
  "{ minProperties: 1 }",
  "{ readOnly: true }",
  "{ anyOf: [ { description: d } ] }",
  "{ anyOf: [ { minimum: 3 } ] }",
  "{ oneOf: [ { minimum: 3 }, { maximum: 1 } ] }",
];
const quietButWrittenAsAnObject = [
  "{ required: [a] }",
  "{ additionalProperties: true }",
  "{ additionalProperties: false }",
  "{ anyOf: [ { required: [a] }, { required: [b] } ] }",
];
const clashing = [
  "{ type: object }",
  "{ type: object, required: [a] }",
  "{ type: object, additionalProperties: true }",
  "{ properties: { a: { type: string } } }",
  "{ additionalProperties: { type: string } }",
];

test("only a member that names a type or a shape can clash with the value of the others", async () => {
  const others = [...quiet, ...quietButWrittenAsAnObject, ...clashing];
  const members = kinds.flatMap(([kind, schema, fits]) =>
    others.flatMap((other, index) => {
      const named = { kind: ref(`${kind}Kind`), other: ref(`Other${index}`) };
      return [
        ["Inline", schema, other],
        ["Named", named.kind, named.other],
        ["Behind", named.other, schema],
      ].map(([way, first, second]) => ({ name: `${kind}${way}${index}`, schema: `{ allOf: [ ${first}, ${second} ] }`, other, fits: way === "Behind" && clashing.includes(other) ? anObject : fits }));
    }),
  );
  const root = path.join(dir, "kinds");
  mkdirSync(root);
  writeFileSync(
    path.join(root, "spec.yaml"),
    `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
${kinds.map(([kind, schema]) => `    ${kind}Kind: ${schema}`).join("\n")}
${others.map((other, index) => `    Other${index}: ${other}`).join("\n")}
${members.map(({ name, schema }) => `    ${name}: ${schema}`).join("\n")}
`,
  );
  const { generated, factories, schemas, failures } = await generate(root);
  const reported = [...generated.stderr.matchAll(/components\.schemas\.(\S+) has allOf members that no generated value fits/g)];
  assert.deepEqual(
    reported.map(([, name]) => name).sort(),
    members.filter(({ other }) => clashing.includes(other)).map(({ name }) => name).sort(),
  );
  for (const { name, schema, other, fits } of members) {
    const value = attempt(factories[`create${name}`]);
    if (!fits(value)) failures.push(`${name} ${schema}: ${shown(value)}`);
    const parsed = schemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`].safeParse(value);
    if (quiet.includes(other) && !parsed.success) failures.push(`${name} ${schema}: zod rejects ${shown(value)}`);
  }
  assert.deepEqual(failures, []);
});

test("a list narrowed by a union type-checks, and steps are only merged when the result is exact", async () => {
  const root = path.join(dir, "narrowed");
  mkdirSync(root);
  const lists = "{ type: array, items: { type: string } }";
  const choices = "{ type: array, items: { type: string, enum: [bb, dog] } }";
  writeFileSync(
    path.join(root, "spec.yaml"),
    `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Choices: { allOf: [ ${lists}, { oneOf: [ ${choices}, { type: string, enum: [bb, dog] } ] } ] }
    Flagged: { allOf: [ ${lists}, { anyOf: [ ${choices}, { type: boolean } ] } ] }
    Unfit: { allOf: [ { type: array, items: { type: integer } }, { type: number }, { oneOf: [ ${choices} ] } ] }
    Mapped: { allOf: [ { anyOf: [ { minimum: 3 } ] }, { additionalProperties: { type: string } } ] }
    Emptied: { allOf: [ ${lists}, { anyOf: [ { allOf: [ { type: number }, { type: string, enum: [bb] } ] } ] } ] }
    Nested: { allOf: [ { anyOf: [ ${choices}, { type: boolean } ] }, { oneOf: [ { properties: { a: { type: string } } }, ${lists}, { type: string, enum: [bb] } ] } ] }
    AnyObject: { type: object }
    Strings: { allOf: [ { type: object, additionalProperties: { type: string } }, { $ref: "#/components/schemas/AnyObject" } ] }
    Third: { type: number, minimum: 1, multipleOf: 0.3333333333333333, allOf: [ { multipleOf: 0.5 } ] }
    Steps: { allOf: [ { type: number, multipleOf: 0.2 }, { type: number, multipleOf: 0.3 } ] }
`,
  );
  const { generated, factories, schemas, failures } = await generate(root);
  assert.match(generated.stderr, /`multipleOf` narrows an allOf member .*components\.schemas\.Third/);
  assert.match(generated.stderr, /components\.schemas\.Emptied has allOf members that no generated value fits/);
  for (const name of ["Choices", "Flagged", "Mapped", "Nested", "Strings", "Third", "Steps"]) {
    for (let run = 0; run < 5; run += 1) {
      const value = attempt(factories[`create${name}`]);
      if (!schemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`].safeParse(value).success) failures.push(`${name}: zod rejects ${shown(value)}`);
    }
  }
  const steps = Array.from({ length: 20 }, () => factories.createSteps() / 0.6);
  assert.ok(steps.every((count) => Math.abs(count - Math.round(count)) < 1e-6), `${steps}`);
  for (const value of [0, 0.6, 1.2, 1.8, 6]) assert.ok(schemas.stepsSchema.safeParse(value).success, `${value}`);
  for (const value of [0.1, 0.2, 0.3, 0.4, 0.9, 1]) assert.ok(!schemas.stepsSchema.safeParse(value).success, `${value}`);
  assert.deepEqual(failures, []);
});

async function generate(root: string) {
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: true, zod: true, faker: true },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return {
    generated,
    failures: typeErrors(root, ["types", "factories", "zod"]),
    factories: await import(pathToFileURL(path.join(root, "gen", "factories.ts")).href),
    schemas: await import(pathToFileURL(path.join(root, "gen", "zod.ts")).href),
  };
}

function typeErrors(root: string, names: string[]): string[] {
  const checked = spawnSync(
    tsc,
    ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", ...names.map((name) => `gen/${name}.ts`)],
    { cwd: root, encoding: "utf8" },
  );
  return (checked.stdout + checked.stderr).split("\n").filter(Boolean);
}
