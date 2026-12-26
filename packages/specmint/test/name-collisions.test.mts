import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-collisions-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

const stubs = [
  "declare module 'zod';",
  "declare module 'msw' {",
  "  export type HttpHandler = object;",
  "  export type Info = { request: Request; params: Record<string, string> };",
  "  export const http: { get(path: string, resolver: (info: Info) => Response | Promise<Response>): HttpHandler };",
  "  export class HttpResponse extends Response {",
  "    constructor(body?: BodyInit | null, init?: ResponseInit);",
  "    static json(body: unknown, init?: ResponseInit): Response;",
  "    static text(body?: string | null, init?: ResponseInit): Response;",
  "    static xml(body?: string | null, init?: ResponseInit): Response;",
  "    static html(body?: string | null, init?: ResponseInit): Response;",
  "  }",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const get = (operationId: string, route = operationId, schema = "{ type: object, properties: { id: { type: string } } }") => `
  /${route}:
    get:
      operationId: ${operationId}
      responses:
        "200": { description: ok, content: { application/json: { schema: ${schema} } } }`;

const object = (name: string) => `
    ${name}: { type: object, properties: { own: { type: string } } }`;

const cases: { title: string; paths: string[]; schemas: string[]; originals: string[][] }[] = [
  {
    title: "a schema factory and a recased operation factory",
    paths: [get("foo")],
    schemas: [object("Foo_Status200")],
    originals: [["schema `Foo_Status200`", "operation `foo`", "`createFooStatus200`"]],
  },
  {
    title: "an acronym schema factory and an operation factory",
    paths: [get("httpFoo")],
    schemas: [object("HTTPFooStatus200")],
    originals: [["schema `HTTPFooStatus200`", "operation `httpFoo`", "`createHttpFooStatus200`"]],
  },
  {
    title: "an enum's Key type and a schema",
    paths: [],
    schemas: ["\n    Status: { type: string, enum: [a, b] }", object("StatusKey")],
    originals: [["schemas `Status` and `StatusKey`", "`StatusKey`"]],
  },
  {
    title: "operations that share handler, alias and client names",
    paths: [get("get_pet", "a"), get("getPet", "b"), get("getHTTPPet", "c"), get("getHttpPet", "d")],
    schemas: [],
    originals: [
      ["the msw handler of operation `get_pet`", "the msw handler of operation `getPet`"],
      ["the msw handler of operation `getHTTPPet`", "the msw handler of operation `getHttpPet`"],
      ["the client function of operation `get_pet`", "the client function of operation `getPet`"],
    ],
  },
  {
    title: "a schema and a success response type",
    paths: [get("getPet")],
    schemas: [object("GetPetResponse")],
    originals: [["schema `GetPetResponse`", "the success response type of operation `getPet`"]],
  },
  {
    title: "a renamed response type with content variants and inline enums",
    paths: [`
  /foo:
    get:
      operationId: foo
      parameters:
        - { name: sort, in: query, schema: { type: string, enum: [a, b] } }
        - { name: Sort, in: query, schema: { type: string, enum: [c, d] } }
      responses:
        "200":
          description: ok
          headers: { X-Mode: { schema: { type: string, enum: [x, y] } } }
          content:
            application/json: { schema: { type: string } }
            text/plain: { schema: { type: string } }`],
    schemas: [object("FooStatus200")],
    originals: [
      ["schema `FooStatus200`", "the status 200 response type of operation `foo`"],
      ["the `sort` query parameter enum", "the `Sort` query parameter enum", "operation `foo`"],
    ],
  },
  {
    title: "client functions and the runtime's barrel exports",
    paths: [get("client"), get("createClient")],
    schemas: [],
    originals: [
      ["the generated code's own `client`", "the client function of operation `client`"],
      ["the generated code's own `createClient`", "the client function of operation `createClient`"],
    ],
  },
  {
    title: "schemas named after globals the generated code relies on",
    paths: [get("getThing", "thing", '{ $ref: "#/components/schemas/Holder" }'), `
  /file:
    get:
      operationId: getFile
      responses:
        "200": { description: ok, content: { application/octet-stream: { schema: { type: string, format: binary } } } }`],
    schemas: [
      ...["Record", "Partial", "Pick", "Omit", "Array", "ReadonlyArray", "Promise", "Blob", "Date", "Extract", "NonNullable", "Response", "Request", "Headers", "FormData", "URLSearchParams", "JSON", "Object", "Number", "String", "Error", "RegExp", "Math", "Parameters"].map(object),
      `
    Holder:
      type: object
      properties:
        map: { type: object, additionalProperties: { type: string } }
        record: { $ref: "#/components/schemas/Record" }
        extract: { $ref: "#/components/schemas/Extract" }
        nonNullable: { $ref: "#/components/schemas/NonNullable" }
        readonlyArray: { $ref: "#/components/schemas/ReadonlyArray" }
        blob: { $ref: "#/components/schemas/Blob" }
        regExp: { $ref: "#/components/schemas/RegExp" }
        code: { type: string, pattern: "^[a-z]+$" }
        tags: { type: array, items: { type: string, enum: [a, b] } }
        rating: { type: number, multipleOf: 0.25, minimum: 0, maximum: 1 }
        both: { allOf: [{ $ref: "#/components/schemas/Record" }, { $ref: "#/components/schemas/Pick" }] }`,
    ],
    originals: ["Record", "Blob", "Extract", "NonNullable", "ReadonlyArray"].map((name) => [
      `the generated code's own \`${name}\``,
      `schema \`${name}\``,
    ]),
  },
  {
    title: "a client function and the barrel file",
    paths: [get("index")],
    schemas: [],
    originals: [["the generated code's own `index`", "the client function of operation `index`"]],
  },
];

for (const [position, { title, paths, schemas, originals }] of cases.entries()) {
  test(`${title} get distinct names, fail validate, and pass tsc --strict`, () => {
    const project = path.join(dir, `case${position}`);
    mkdirSync(project);
    writeFileSync(
      path.join(project, "spec.yaml"),
      `openapi: 3.0.3
info: { title: collisions, version: "1" }
paths:${paths.length ? paths.join("") : " {}"}
components:
  schemas:${schemas.length ? schemas.join("") : " {}"}
`,
    );
    writeFileSync(path.join(project, "stubs.d.ts"), stubs);
    writeFileSync(path.join(project, "package.json"), JSON.stringify({ type: "module" }));
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
        plugins: { ts: true, zod: true, faker: true, msw: { parser: "faker", handlers: true }, client: true },
      }),
    );
    const run = (...args: string[]) => spawnSync(process.execPath, [cli, ...args], { cwd: project, encoding: "utf8" });

    const validated = run("validate", "-c", "specmint.config.json");
    assert.equal(validated.status, 1, validated.stderr);
    const problems = validated.stderr.split("\n");
    for (const parts of originals) {
      assert.ok(
        problems.some((line) => parts.every((part) => line.includes(part))),
        `no problem names ${parts.join(" and ")}:\n${validated.stderr}`,
      );
    }

    const generated = run("--force");
    assert.equal(generated.status, 0, generated.stderr);
    assert.deepEqual(
      generated.stderr.split("\n").filter((line) => line.includes("both name")),
      problems.filter((line) => line.includes("both name")).map((line) => line.replace(/^error:/, "warning:")),
    );

    const files = readdirSync(path.join(project, "gen"), { recursive: true, encoding: "utf8" })
      .filter((file) => file.endsWith(".ts"))
      .map((file) => path.join(project, "gen", file));
    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--allowImportingTsExtensions",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        path.join(project, "stubs.d.ts"),
        ...files,
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}
