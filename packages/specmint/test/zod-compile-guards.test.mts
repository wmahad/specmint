import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /items/{id}:
    put:
      operationId: putItem
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer, minimum: 1 } }
        - { name: q, in: query, schema: { type: string, minLength: 2 } }
      requestBody:
        required: true
        content: { application/json: { schema: { $ref: "#/components/schemas/Item" } } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Item" } } }
        "404":
          description: missing
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /tree:
    get:
      operationId: getTree
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } }
  /count:
    get:
      operationId: getCount
      parameters:
        - { name: from, in: query, schema: { type: integer } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: integer } } }
components:
  schemas:
    Owner:
      type: object
      required: [item]
      properties:
        item: { $ref: "#/components/schemas/Item" }
    Item:
      type: object
      required: [code, count, kind]
      properties:
        code: { type: string, minLength: 2, pattern: "^[A-Z]+$" }
        count: { type: integer, minimum: 1 }
        kind: { $ref: "#/components/schemas/Kind" }
        id: { type: string, format: uuid }
        at: { type: string, format: date-time }
        link: { type: string, format: uri }
        note: { type: string, nullable: true }
        extra: { type: object, additionalProperties: { type: integer } }
    Kind: { type: string, enum: [a, b] }
    Count: { type: integer, minimum: 0 }
    Link: { type: string, format: uri }
    Problem:
      type: object
      required: [message]
      properties:
        message: { type: string }
    Choice:
      oneOf:
        - $ref: "#/components/schemas/Problem"
        - $ref: "#/components/schemas/Owner"
    Either:
      oneOf:
        - $ref: "#/components/schemas/Count"
        - $ref: "#/components/schemas/Link"
    Animal:
      oneOf:
        - $ref: "#/components/schemas/Cat"
        - $ref: "#/components/schemas/Dog"
      discriminator: { propertyName: type }
    Cat:
      type: object
      required: [type]
      properties:
        type: { type: string }
        meows: { type: boolean }
    Dog:
      type: object
      required: [type]
      properties:
        type: { type: string }
        barks: { type: boolean }
    Based:
      allOf:
        - $ref: "#/components/schemas/Problem"
        - type: object
          properties:
            code: { type: integer }
    ItemAlias: { $ref: "#/components/schemas/Item" }
    ProblemAlias: { $ref: "#/components/schemas/Problem" }
    AliasHolder:
      type: object
      required: [item]
      properties:
        item: { $ref: "#/components/schemas/ItemAlias" }
        either: { type: array, items: { $ref: "#/components/schemas/AliasChoice" } }
    AliasChoice:
      oneOf:
        - $ref: "#/components/schemas/ProblemAlias"
        - $ref: "#/components/schemas/Count"
    AliasAnimal:
      oneOf:
        - $ref: "#/components/schemas/CatAlias"
        - $ref: "#/components/schemas/Dog"
      discriminator: { propertyName: type }
    CatAlias: { $ref: "#/components/schemas/Cat" }
    SharedTag:
      oneOf:
        - type: object
          required: [t]
          properties: { t: { type: string, enum: [a, b] }, x: { type: string } }
        - type: object
          required: [t]
          properties: { t: { type: string, enum: [b, c] }, y: { type: string } }
      discriminator: { propertyName: t }
    Magic:
      type: object
      properties:
        __proto__: { type: string }
        plain: { type: string }
    Tree:
      type: object
      properties:
        children: { type: array, items: { $ref: "#/components/schemas/Tree" } }
    Forest:
      type: array
      items: { $ref: "#/components/schemas/Forest" }
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-compile-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const modes = { zod: {}, mini: { mini: true } } as const;
const variants = {
  plain: { typeGuards: true },
  compiled: { typeGuards: true, compile: true },
  strict: { typeGuards: true, compile: { strict: true } },
  strictCoerced: { compile: { strict: true }, coercion: true },
  strictXor: { compile: { strict: true }, oneOfType: "xor" },
} as const;

type Mode = keyof typeof modes;
type Variant = keyof typeof variants;

const project = (mode: Mode, variant: Variant) => path.join(dir, `${mode}-${variant}`);
const warnings = new Map<string, string>();

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generate(root: string, zod: object): string {
  mkdirSync(root);
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({
      input: "../spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: true, zod },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return generated.stderr;
}

function typecheck(root: string, files: string[]): void {
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--module", "nodenext",
      "--moduleResolution", "nodenext",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--allowImportingTsExtensions",
      "--verbatimModuleSyntax",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      ...files,
    ],
    { cwd: root, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "spec.yaml"), spec);
  for (const [mode, modeOptions] of Object.entries(modes)) {
    for (const [variant, options] of Object.entries(variants)) {
      const root = project(mode as Mode, variant as Variant);
      warnings.set(`${mode}-${variant}`, generate(root, { ...modeOptions, ...options }));
    }
  }
});

const guardCheck = (zod: string) => `
import * as z from "${zod}";
import type { Forest, Item, Tree } from "./gen/types.ts";
import { assertForest, assertItem, isForest, isItem, isTree, itemSchema } from "./gen/zod.ts";

export function narrowed(value: unknown): Item | undefined {
  // @ts-expect-error
  const before: Item = value;
  void before;
  if (isItem(value)) {
    const item: Item = value;
    return item;
  }
  return undefined;
}

export function asserted(value: unknown): Item {
  assertItem(value);
  return value;
}

export function forest(value: unknown): Forest | undefined {
  return isForest(value) ? value : undefined;
}

export function assertedForest(value: unknown): Forest {
  assertForest(value);
  return value;
}

export function tree(value: unknown): Tree | undefined {
  return isTree(value) ? value : undefined;
}

declare const item: z.infer<typeof itemSchema>;
export const fromSchema: Item = item;
`;

for (const mode of Object.keys(modes) as Mode[]) {
  const importPath = mode === "mini" ? "zod/mini" : "zod";

  for (const variant of Object.keys(variants) as Variant[]) {
    test(`${mode} ${variant}: the schemas type-check under tsc --strict`, () => {
      const root = project(mode, variant);
      const files = tsFiles(path.join(root, "gen"));
      if (variant === "strictCoerced" || variant === "strictXor") {
        typecheck(root, files);
        return;
      }
      writeFileSync(path.join(root, "check.mts"), guardCheck(importPath));
      typecheck(root, ["check.mts", ...files]);
    });
  }

  const load = async (variant: Variant) => import(pathToFileURL(path.join(project(mode, variant), "gen", "zod.ts")).href);

  const valid = { code: "AB", count: 1, kind: "a", id: "8f14e45f-ceea-4672-9f3b-1b5c3a2d4e5f", at: "2020-01-02T03:04:05Z", link: "https://a.example", note: null, extra: { x: 1 } };
  const corpus: Record<string, unknown[]> = {
    itemSchema: [valid, { ...valid, code: "a" }, { ...valid, count: 0 }, { ...valid, kind: "c" }, { ...valid, id: "nope" }, { ...valid, at: "yesterday" }, { ...valid, link: "nope" }, { ...valid, extra: { x: "1" } }, { code: "AB" }, null, "AB"],
    ownerSchema: [{ item: valid }, { item: { ...valid, count: 0 } }, {}],
    countSchema: [0, -1, 1.5, "1"],
    linkSchema: ["https://a.example", "nope"],
    choiceSchema: [{ message: "x" }, { item: valid }, { message: "x", item: valid }, { message: "x", extra: 1 }],
    eitherSchema: [1, "https://a.example", "nope", -1],
    animalSchema: [{ type: "Cat", meows: true }, { type: "Dog", barks: true }, { type: "Cow" }, { type: "Cat", meows: 1 }],
    basedSchema: [{ message: "x", code: 1 }, { message: "x", code: "1" }, { code: 1 }],
    aliasHolderSchema: [{ item: valid, either: [{ message: "x" }, 1] }, { item: valid, either: [{ message: "x", extra: 1 }] }, { item: {} }],
    aliasChoiceSchema: [{ message: "x" }, { message: "x", extra: 1 }, 3, -1],
    aliasAnimalSchema: [{ type: "CatAlias", meows: true }, { type: "Dog" }, { type: "Cat" }],
    sharedTagSchema: [{ t: "a", x: "1" }, { t: "b" }, { t: "c", y: "1" }, { t: "d" }, { t: "a", y: "1" }],
    magicSchema: [{ plain: "x" }, { plain: 1 }],
    treeSchema: [{}, { children: [{ children: [] }] }, { children: [{ children: 1 }] }],
    forestSchema: [[], [[[]]], [1]],
    putItemPathSchema: [{ id: 1 }, { id: 0 }, {}],
    putItemQuerySchema: [{}, { q: "ab" }, { q: "a" }],
    putItemStatus200Schema: [valid, { ...valid, count: 0 }],
    getCountStatus200Schema: [1, 1.5, "1"],
  };

  test(`${mode}: compiled schemas, plain or strict, accept and reject exactly what the plain schemas do`, async () => {
    const plain = await load("plain");
    for (const variant of ["compiled", "strict"] as const) {
      const compiled = await load(variant);
      for (const [name, values] of Object.entries(corpus)) {
        for (const value of values) {
          assert.deepEqual(
            compiled[name].safeParse(value),
            plain[name].safeParse(value),
            `${variant} ${name} ${JSON.stringify(value)}`,
          );
        }
      }
    }
  });

  test(`${mode}: compile puts the fast path on the schemas it can compile and leaves the recursive ones alone`, async () => {
    const plain = await load("plain");
    const strict = await load("strict");
    for (const name of ["itemSchema", "ownerSchema", "countSchema", "choiceSchema", "animalSchema", "basedSchema", "putItemPathSchema", "putItemStatus200Schema", "itemAliasSchema", "aliasHolderSchema", "aliasChoiceSchema", "aliasAnimalSchema", "sharedTagSchema"]) {
      assert.equal(typeof strict[name]._zod.bag.validator, "function", name);
      assert.equal(plain[name]._zod.bag.validator, undefined, name);
    }
    for (const name of ["treeSchema", "forestSchema", "getTreeStatus200Schema", "magicSchema"]) {
      assert.equal(strict[name]._zod.bag.validator, undefined, name);
    }
    assert.match(warnings.get(`${mode}-strict`) ?? "", /Tree and Forest are recursive or reach a recursive schema, which z\.compile cannot compile, so zod\.ts leaves them uncompiled/);
  });

  test(`${mode}: strict compile loads with coerced and z.xor roots left uncompiled and still coerces`, async () => {
    const coerced = await load("strictCoerced");
    assert.equal(coerced.countSchema.parse("3"), 3);
    assert.equal(coerced.countSchema._zod.bag.validator, undefined);
    assert.equal(coerced.itemSchema.parse({ ...valid, count: "2" }).count, 2);
    assert.equal(typeof coerced.itemSchema._zod.bag.validator, "function");
    assert.match(warnings.get(`${mode}-strictCoerced`) ?? "", /coerce their value, which z\.compile cannot compile/);
    const xor = await load("strictXor");
    assert.equal(xor.eitherSchema.safeParse(1).success, true);
    assert.equal(xor.eitherSchema._zod.bag.validator, undefined);
    assert.match(warnings.get(`${mode}-strictXor`) ?? "", /are z\.xor unions, which z\.compile cannot compile/);
  });

  for (const variant of ["plain", "strict"] as const) {
    test(`${mode} ${variant}: the is guards answer like safeParse and the assert functions throw Zod's error`, async () => {
      const schemas = await load(variant);
      for (const [guard, schema] of [["Item", "itemSchema"], ["Owner", "ownerSchema"], ["Tree", "treeSchema"], ["Forest", "forestSchema"], ["Animal", "animalSchema"], ["Choice", "choiceSchema"], ["AliasHolder", "aliasHolderSchema"], ["SharedTag", "sharedTagSchema"]] as const) {
        for (const value of corpus[schema]) {
          const ok = schemas[schema].safeParse(value).success;
          assert.equal(schemas[`is${guard}`](value), ok, `is${guard} ${JSON.stringify(value)}`);
          if (ok) {
            assert.equal(schemas[`assert${guard}`](value), undefined);
          } else {
            assert.throws(() => schemas[`assert${guard}`](value), { name: mode === "mini" ? "$ZodError" : "ZodError" });
          }
        }
      }
    });
  }
}

test("mini: true with importPath zod stops the run with a config error naming the fix", () => {
  const root = path.join(dir, "mini-conflict");
  mkdirSync(root);
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({ input: "../spec.yaml", output: { path: "gen" }, plugins: { zod: { mini: true, importPath: "zod" } } }),
  );
  const result = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /`mini: true` writes the functional forms of zod\/mini, such as z\.catchall and z\.extend, which `zod` does not export; import from `zod\/mini`, or set mini to false/);
});

test("the generated zod.ts of mini: true imports zod/mini", () => {
  const zod = readFileSync(path.join(project("mini", "plain"), "gen", "zod.ts"), "utf8");
  assert.match(zod, /^import \* as z from 'zod\/mini';$/m);
});

test("a named root barrel re-exports the guards beside their schemas and type-checks", () => {
  const root = path.join(dir, "barrel");
  mkdirSync(root);
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({
      input: "../spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" }, barrel: { type: "named" } },
      plugins: { ts: true, zod: { mini: true, compile: true, typeGuards: true } },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  writeFileSync(
    path.join(root, "check.mts"),
    `import { assertItem, isItem, type Item } from "./gen/index.ts";
export const read = (value: unknown): Item | undefined => (isItem(value) ? value : undefined);
export function demand(value: unknown): Item {
  assertItem(value);
  return value;
}
`,
  );
  typecheck(root, ["check.mts"]);
});

const mappedSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /events/{id}:
    put:
      operationId: putEvent
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer, format: int64, minimum: 1 } }
      requestBody:
        required: true
        content: { application/json: { schema: { $ref: "#/components/schemas/Event" } } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Event" } } }
components:
  schemas:
    Event:
      type: object
      required: [id, at]
      properties:
        id: { type: integer, format: int64, minimum: 1 }
        at: { type: string, format: date-time }
        level: { type: string, enum: [low, high] }
        meta: {}
        due: { allOf: [ { type: string }, { format: date-time } ] }
        total: { allOf: [ { type: integer }, { format: int64 } ] }
    When: { type: string, format: date-time }
    Big: { type: integer, format: int64 }
    Moments:
      type: array
      items:
        oneOf:
          - { type: string, format: date-time }
          - { $ref: "#/components/schemas/Moments" }
`;

const mappedAdapter = { dateType: "date", integerType: "bigint", enums: "root" };
const iso = "2024-01-02T03:04:05Z";
const mappedCorpus: Record<string, unknown[]> = {
  eventSchema: [{ id: 1, at: iso }, { id: 1n, at: new Date(iso), level: "low", meta: 5 }, { id: 0, at: iso }, { id: "7", at: iso }, { id: 1, at: "nope" }, { id: true, at: iso }, { id: 1, at: null }, {}],
  whenSchema: [iso, new Date(iso), "nope", 5, null],
  bigSchema: [1, 1n, "2", 1.5, true],
  momentsSchema: [[iso, [iso]], [[new Date(iso)]], [5]],
};

function mappedProject(name: string, zod: object): string {
  const root = path.join(dir, name);
  mkdirSync(root);
  writeFileSync(path.join(root, "spec.yaml"), mappedSpec);
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      adapter: mappedAdapter,
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: true, zod, client: { validator: "zod" } },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return root;
}

for (const mode of Object.keys(modes) as Mode[]) {
  for (const coercion of [false, true]) {
    test(`${mode}${coercion ? " coerced" : ""}: with dateType date and integerType bigint, compiled schemas and guards agree with the plain ones`, async () => {
      const options = { ...modes[mode], coercion, typeGuards: true };
      const loadZod = (root: string) => import(pathToFileURL(path.join(root, "gen", "zod.ts")).href);
      const plainRoot = mappedProject(`mapped-${mode}-${coercion}-plain`, options);
      const strictRoot = mappedProject(`mapped-${mode}-${coercion}-strict`, { ...options, compile: { strict: true } });
      typecheck(plainRoot, tsFiles(path.join(plainRoot, "gen")));
      typecheck(strictRoot, tsFiles(path.join(strictRoot, "gen")));
      const [plain, strict] = [await loadZod(plainRoot), await loadZod(strictRoot)];
      for (const name of ["eventSchema", "whenSchema", "bigSchema"]) {
        assert.equal(typeof strict[name]._zod.bag.validator, "function", name);
      }
      assert.deepEqual(plain.eventSchema.parse({ id: "7", at: iso, meta: 5 }), { id: 7n, at: new Date(iso), meta: 5 });
      for (const [name, values] of Object.entries(mappedCorpus)) {
        const guard = name.replace(/^(.)(.*)Schema$/, (_, first: string, rest: string) => first.toUpperCase() + rest);
        for (const [at, value] of values.entries()) {
          const expected = plain[name].safeParse(value);
          assert.deepEqual(strict[name].safeParse(value), expected, `${name} ${at}`);
          for (const schemas of [plain, strict]) {
            assert.equal(schemas[`is${guard}`](value), expected.success, `is${guard} ${at}`);
            if (expected.success) {
              schemas[`assert${guard}`](value);
            } else {
              assert.throws(() => schemas[`assert${guard}`](value));
            }
          }
        }
      }
    });
  }

  test(`${mode}: the guard of a recursive schema that reaches a Date does not claim its declared type`, () => {
    const root = mappedProject(`mapped-${mode}-narrowing`, { ...modes[mode], typeGuards: true });
    writeFileSync(
      path.join(root, "check.mts"),
      `import type { Moments } from "./gen/types.ts";
import { isMoments } from "./gen/zod.ts";
export function read(value: unknown): Moments | undefined {
  // @ts-expect-error
  return isMoments(value) ? value : undefined;
}
`,
    );
    typecheck(root, ["check.mts"]);
  });

  test(`${mode} compiled: the client validates the values it revived`, async () => {
    const root = mappedProject(`mapped-${mode}-client`, { ...modes[mode], compile: { strict: true }, typeGuards: true });
    typecheck(root, tsFiles(path.join(root, "gen")));
    const api = await import(pathToFileURL(path.join(root, "gen", "clients", "index.ts")).href);
    const answers = [`{"id":2,"at":"${iso}","meta":[1],"due":"${iso}","total":3}`, `{"id":0,"at":"${iso}"}`];
    const sent: string[] = [];
    const original = globalThis.fetch;
    globalThis.fetch = async (input, init) => {
      sent.push(await new Request(input, init).text());
      return new Response(answers.shift(), { status: 200, headers: { "content-type": "application/json" } });
    };
    try {
      const call = { baseURL: "http://localhost", path: { id: 1n }, body: { id: 1n, at: new Date(iso) } };
      const { data } = await api.putEvent(call);
      assert.deepEqual(data, { id: 2n, at: new Date(iso), meta: [1], due: new Date(iso), total: 3n });
      assert.deepEqual(JSON.parse(sent[0] ?? ""), { id: 1, at: new Date(iso).toISOString() });
      await assert.rejects(api.putEvent(call), (error) => api.isValidationError(error));
      await assert.rejects(api.putEvent({ ...call, body: { id: 0n, at: new Date(iso) } }), (error) => api.isValidationError(error));
      assert.equal(sent.length, 2);
    } finally {
      globalThis.fetch = original;
    }
  });
}
