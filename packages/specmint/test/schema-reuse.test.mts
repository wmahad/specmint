import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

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

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-schema-reuse-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(path.join(dir, "stubs.d.ts"), mswStub);

const pet = "type: object, required: [name], properties: { name: { type: string, minLength: 1 }, born: { type: string, format: date-time }, count: { type: integer, format: int64 }, mood: { type: string, enum: [happy, sad] }, owner: { $ref: '#/components/schemas/Owner' } }";
const problem = "type: object, required: [detail], properties: { detail: { type: string } }";
const json = (schema: string) => `{ application/json: { schema: { ${schema} } } }`;

const spec = `openapi: 3.0.3
info: { title: reuse, version: "1" }
paths:
  /pets:
    post:
      operationId: createPet
      requestBody: { required: true, content: ${json(`description: inline, ${pet}`)} }
      responses:
        "200": { description: ok, content: ${json(pet)} }
        "404": { description: missing, content: ${json(problem)} }
  /toys:
    post:
      operationId: createToy
      requestBody:
        content:
          application/json: { schema: { ${pet} } }
          text/json: { schema: { ${pet} } }
      responses:
        "201":
          description: ok
          content:
            application/json: { schema: { ${pet} } }
            application/problem+json: { schema: { ${problem} } }
        "400": { description: bad, content: ${json(problem)} }
        "500": { description: broken, content: ${json(problem)} }
  /cats:
    post:
      operationId: createCat
      requestBody: { content: ${json("$ref: '#/components/schemas/CreateCatBody'")} }
      responses:
        "200": { description: ok, content: ${json("$ref: '#/components/schemas/Owner'")} }
        "404": { description: missing, content: ${json("$ref: '#/components/schemas/CreateCatError'")} }
components:
  schemas:
    Owner: { type: object, properties: { name: { type: string }, since: { type: string, format: date-time } } }
    CreatePetBody: { ${pet} }
    CreatePetResponse: { ${pet} }
    CreatePetError: { ${problem} }
    CreateToyBodyJson: { ${pet} }
    CreateToyStatus201Json: { ${pet} }
    CreateToyStatus400: { ${problem} }
    CreateCatBody: { ${pet} }
    CreateCatResponse: { $ref: "#/components/schemas/Owner" }
    CreateCatError: { ${problem} }
`;

const everyPlugin = {
  ts: true,
  faker: true,
  msw: { parser: "faker" },
  zod: true,
  client: { validator: "zod" },
  reactQuery: { hooks: true },
};

const settings: [string, object, object][] = [
  ["defaults", {}, {}],
  ["mapped", { dateType: "date", integerType: "bigint" }, {}],
  ["root-enums", { enums: "root" }, {}],
  ["preserved", { discriminator: "preserve" }, { zod: { inferred: true } }],
  ["local-operations", {}, { ts: { operations: "inline" }, reactQuery: false }],
  ["ts-enums", {}, { ts: { enum: { type: "enum" }, stripReadonly: false } }],
  ["coerced", { dateType: "date" }, { zod: { coercion: true } }],
];

function generated(name: string): string {
  return path.join(dir, name, "gen");
}

for (const [name, adapter, plugins] of settings) {
  mkdirSync(path.join(dir, name));
  writeFileSync(path.join(dir, name, "spec.yaml"), spec);
  writeFileSync(
    path.join(dir, name, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      adapter: { ...adapter, validate: "strict" },
      plugins: { ...everyPlugin, ...plugins },
    }),
  );
  test(`strict passes and nothing is renamed with ${name}`, () => {
    const run = spawnSync(process.execPath, [cli, "--force"], { cwd: path.join(dir, name), encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stderr, /^note: the request body of createPet reuses CreatePetBody \(same schema\)/m);
    for (const file of readdirSync(generated(name), { recursive: true, encoding: "utf8" })) {
      if (file.endsWith(".ts")) {
        assert.doesNotMatch(readFileSync(path.join(generated(name), file), "utf8"), /\w_2\b/, file);
      }
    }
  });
}

test("every setting's output passes tsc --strict", () => {
  const files = settings.flatMap(([name]) =>
    readdirSync(generated(name), { recursive: true, encoding: "utf8" })
      .filter((file) => file.endsWith(".ts"))
      .map((file) => path.join(generated(name), file)),
  );
  const checked = spawnSync(
    tsc,
    ["--noEmit", "--strict", "--noUnusedLocals", "--module", "esnext", "--moduleResolution", "bundler", "--target", "es2023", "--lib", "es2023,dom", "--skipLibCheck", "--types", "", "--pretty", "false", "--allowImportingTsExtensions", path.join(dir, "stubs.d.ts"), ...files],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
  assert.equal(checked.status, 0);
});

test("the shared zod schema checks both the request and the response", async () => {
  const zod = await import(pathToFileURL(path.join(generated("defaults"), "zod.ts")).href);
  assert.equal(zod.createPetBodySchema.safeParse({ name: "Rex" }).success, true);
  assert.equal(zod.createPetBodySchema.safeParse({ name: "" }).success, false);
  assert.equal(zod.createPetStatus200Schema.safeParse({ name: "Rex" }).success, true);
  assert.equal(zod.createPetErrorSchema.safeParse({}).success, false);
});
