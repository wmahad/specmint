import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-inline-imports-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));

const enumTypes = ["enum", "constEnum", "literal", "inlineLiteral", "asConst"];
const typesGlobals = ["Blob", "Record"];

const ref = (name: string) => ({ $ref: `#/components/schemas/${name}` });
const json = (schema: unknown) => ({ "application/json": { schema } });

const others = {
  faker: true,
  msw: { parser: "faker" },
  client: { returnType: "full" },
  reactQuery: { hooks: true, suspense: true, returnType: "full", infinite: { queryParam: "cursor", initialPageParam: "cat", getNextPageParam: "() => undefined" } },
  swr: { output: { path: "swr" }, returnType: "full" },
};

function specWith(names: string[], operationIds: string[] = []): string {
  const object = { type: "object", required: ["id"], properties: { id: { type: "string" }, kind: ref("Kind"), at: { type: "string", format: "date-time" } } };
  const everyName = { type: "object", properties: Object.fromEntries(names.map((name, at) => [`p${at}`, ref(name)])) };
  const operation = (id: string, name: string) => ({
    operationId: id,
    parameters: [
      { name: "cursor", in: "query", schema: ref("Kind") },
      { name: "sort", in: "query", schema: ref(name) },
    ],
    requestBody: { content: json(ref(name)) },
    responses: {
      "200": { description: "ok", headers: { "x-kind": { schema: ref("Kind") } }, content: json(everyName) },
      "404": { description: "missing", content: json(ref(name)) },
    },
  });
  const paths = names.map((name, at) => {
    const { requestBody: _, ...get } = operation(operationIds[at * 2] ?? `list${at}x`, name);
    return [`/p${at}`, { get, post: operation(operationIds[at * 2 + 1] ?? `add${at}x`, name) }];
  });
  return JSON.stringify({
    openapi: "3.0.3",
    info: { title: "names", version: "1" },
    paths: Object.fromEntries(paths),
    components: {
      schemas: {
        Kind: { type: "string", enum: ["cat", "dog"] },
        Tagged: { oneOf: [ref("Cat"), ref("Dog")], discriminator: { propertyName: "kind", mapping: { cat: ref("Cat").$ref, dog: ref("Dog").$ref } } },
        Cat: { type: "object", required: ["kind"], properties: { kind: ref("Kind") } },
        Dog: { type: "object", required: ["kind"], properties: { kind: ref("Kind") } },
        ...Object.fromEntries(names.map((name) => [name, object])),
      },
    },
  });
}

function generate(name: string, spec: string, ts: object, options: { adapter?: object; typesOnly?: boolean } = {}): string {
  const root = path.join(dir, name);
  mkdirSync(root);
  writeFileSync(path.join(root, "spec.json"), spec);
  writeFileSync(
    path.join(root, "specmint.config.json"),
    JSON.stringify({
      input: "spec.json",
      adapter: { validate: "strict", ...options.adapter },
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: { operations: "inline", ...ts }, ...(options.typesOnly ? {} : others) },
    }),
  );
  const run = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(run.status, 0, `${name}: ${run.stderr}`);
  assert.doesNotMatch(run.stdout + run.stderr, /_2|already|both generate/, name);
  return path.join(root, "gen");
}

function sources(gen: string): Map<string, string> {
  return new Map(
    readdirSync(gen, { recursive: true, encoding: "utf8" })
      .filter((file) => file.endsWith(".ts") && !file.startsWith(".specmint"))
      .map((file) => [file.replaceAll("\\", "/"), readFileSync(path.join(gen, file), "utf8")]),
  );
}

function assertTypeChecks(...gens: string[]): void {
  const files = gens.flatMap((gen) => [...sources(gen).keys()].map((file) => path.join(gen, file)));
  const checked = spawnSync(
    tsc,
    ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2023", "--lib", "es2023,dom,dom.iterable", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", ...files],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
}

const usedNames = [
  ...new Set(
    [...sources(generate("names", specWith(["Pet"]), {}))]
      .filter(([file]) => file !== "types.ts")
      .flatMap(([, source]) => source.replaceAll(/'[^'\n]*'/g, "").match(/\b[A-Z][A-Za-z]*\b/g) ?? []),
  ),
]
  .filter((name) => !typesGlobals.includes(name) && !/^(Pet|Kind|Cat|Dog|Tagged)(Key)?$/.test(name))
  .concat("Types")
  .sort();

test("the names collected from the generated files hold those each plugin is known to use", () => {
  for (const name of ["Options", "RequestResult", "HttpResponse", "HttpHandler", "Partial", "UseQueryResult", "QueryKey", "Error", "TData"]) {
    assert.ok(usedNames.includes(name), `${name} is not in ${usedNames.join(", ")}`);
  }
});

for (const type of enumTypes) {
  test(`enum.type ${type}: schemas named like anything the inline files use keep their names, without a warning, and type-check`, () => {
    const gen = generate(`every-${type}`, specWith(usedNames), { enum: { type } });
    const files = sources(gen);
    const alone = sources(generate(`alone-${type}`, specWith(usedNames), { enum: { type } }, { typesOnly: true }));
    assert.equal(files.get("types.ts"), alone.get("types.ts"));
    for (const name of ["Options", "RequestResult", "HttpResponse", "Error"]) {
      assert.match(files.get("types.ts") ?? "", new RegExp(`^export type ${name} = `, "m"));
    }
    for (const [file, source] of files) {
      if (file !== "types.ts" && !file.endsWith("index.ts")) {
        assert.match(source, /^import (type )?\* as types from '\.\.?\/types\.ts';$/m, file);
        assert.doesNotMatch(source, /^import .*\{[^}]*\} from '\.\.?\/types\.ts';$/m, file);
      }
    }
    assertTypeChecks(gen);
  });
}

test("an enum member used as a value imports the namespace as a value", () => {
  for (const type of ["enum", "constEnum"]) {
    const hooks = sources(generate(`value-${type}`, specWith(["Pet"]), { enum: { type } })).get("hooks/list0x.ts") ?? "";
    assert.match(hooks, /^import \* as types from '\.\.\/types\.ts';$/m);
    assert.match(hooks, /initialPageParam: types\.Kind\.cat,/);
  }
});

test("the namespace steps aside for a name the files declare", () => {
  const gen = generate("own-types", specWith(["Pet"], ["types", "addTypes"]), {});
  const files = sources(gen);
  assert.match(files.get("clients/types.ts") ?? "", /^import type \* as types_2 from/m);
  assert.match(files.get("clients/types.ts") ?? "", /^export function types</m);
  assert.match(files.get("handlers.ts") ?? "", /^import type \* as types from/m);
  assertTypeChecks(gen);
});

test("mapped types, other client return types and object styles type-check through the namespace", () => {
  const names = ["Options", "HttpResponse", "Error", "Promise"];
  assertTypeChecks(
    generate("mapped", specWith(names), { syntaxType: "interface", arrayType: "generic" }, { adapter: { dateType: "date", integerType: "bigint" } }),
    generate("undefined", specWith(names), { optionalType: "undefined", enum: { type: "asConst", typeSuffix: "" } }),
  );
});
