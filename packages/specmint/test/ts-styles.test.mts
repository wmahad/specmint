import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

const mswStub = [
  "declare module 'msw' {",
  "  export type HttpHandler = { readonly info: object };",
  "  export type Info = { request: Request; params: Record<string, string | readonly string[] | undefined> };",
  "  type Resolver = (info: Info) => Response | Promise<Response>;",
  "  type Method = (path: string, resolver: Resolver) => HttpHandler;",
  "  export const http: { all: Method; get: Method; post: Method; put: Method; patch: Method; delete: Method; head: Method; options: Method };",
  "  export class HttpResponse<T = unknown> extends Response {",
  "    constructor(body?: BodyInit | null, init?: ResponseInit);",
  "    static json<T>(body: T, init?: ResponseInit): HttpResponse<T>;",
  "    static text(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static xml(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static html(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "  }",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-ts-styles-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "stubs.d.ts"), mswStub);

const specs = readdirSync(fixtures).filter((file) => file.endsWith(".openapi.yaml") && file !== "broken.openapi.yaml");

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generateAndCheck(label: string, ts: object, flags: string[]): void {
  const files: string[] = [];
  for (const spec of specs) {
    const project = path.join(dir, label, spec.replace(/\.openapi\.yaml$/, ""));
    mkdirSync(project, { recursive: true });
    copyFileSync(path.join(fixtures, spec), path.join(project, "spec.yaml"));
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts, faker: true, msw: { parser: "faker" }, zod: true, client: true, reactQuery: { hooks: true, suspense: true, infinite: true } },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, `${spec}: ${generated.stderr}`);
    files.push(...tsFiles(path.join(project, "gen")));
  }
  const checked = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--noUnusedParameters",
      ...flags,
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      path.join(dir, "stubs.d.ts"),
      ...files,
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
  assert.equal(checked.status, 0);
}

const enumStyles: [string, object][] = [
  ["enum", { type: "enum" }],
  ["constEnum", { type: "constEnum", keyCasing: "none" }],
  ["literal", { type: "literal" }],
  ["inlineLiteral", { type: "inlineLiteral" }],
  ["asConst", { type: "asConst", constCasing: "pascalCase", typeSuffix: "", keyCasing: "screamingSnakeCase" }],
];

for (const [label, enumOptions] of enumStyles) {
  test(`every fixture with enum.type ${label} and every plugin passes tsc --strict --noUnusedLocals --noUnusedParameters`, () => {
    generateAndCheck(`enum-${label}`, { enum: enumOptions }, []);
  });
}

const optionalTypes: [string, object][] = [
  ["questionToken", { optionalType: "questionToken" }],
  ["undefined", { optionalType: "undefined", arrayType: "generic" }],
  ["questionTokenAndUndefined", { optionalType: "questionTokenAndUndefined", operations: "inline" }],
];

for (const [label, ts] of optionalTypes) {
  test(`every fixture with optionalType ${label} and every plugin passes tsc --strict --exactOptionalPropertyTypes`, () => {
    generateAndCheck(`optional-${label}`, ts, ["--exactOptionalPropertyTypes"]);
  });
}

test("every fixture with inline operation types and every plugin passes tsc --strict", () => {
  generateAndCheck("operations-inline", { operations: "inline", enum: { type: "enum" } }, []);
});

test("a __proto__ value or property survives as an own key at runtime", async () => {
  const project = path.join(dir, "proto");
  mkdirSync(project, { recursive: true });
  writeFileSync(
    path.join(project, "spec.json"),
    `{
      "openapi": "3.0.3",
      "info": { "title": "t", "version": "1" },
      "paths": {},
      "components": { "schemas": {
        "Magic": { "type": "string", "enum": ["__proto__", "plain"] },
        "Holder": { "type": "object", "required": ["__proto__"], "properties": { "__proto__": { "type": "string" } } }
      } }
    }`,
  );
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.json",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: true, faker: true, zod: true },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  const load = (file: string) => import(pathToFileURL(path.join(project, "gen", file)).href);
  const { magic } = await load("types.ts");
  assert.deepEqual(Object.values(magic), ["__proto__", "plain"]);
  const { createHolder } = await load("factories.ts");
  assert.ok(Object.hasOwn(createHolder(), "__proto__"));
  const { holderSchema } = await load("zod.ts");
  assert.ok(Object.hasOwn(holderSchema.shape, "__proto__"));
});
