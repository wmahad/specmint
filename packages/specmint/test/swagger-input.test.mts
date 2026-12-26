import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-swagger-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const mswStub = [
  "declare module 'msw' {",
  "  export type HttpHandler = object;",
  "  export type Info = { request: Request; params: Record<string, string> };",
  "  type Resolver = (info: Info) => Response | Promise<Response>;",
  "  type Route = (path: string, resolver: Resolver) => HttpHandler;",
  "  export const http: { get: Route; post: Route; put: Route; delete: Route };",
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

const plugins = { ts: true, faker: { seed: 1 }, msw: true, zod: true, client: true };

function files(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .sort();
}

function generate(input: string, out: string): string {
  const config = `${out}.config.json`;
  writeFileSync(
    path.join(dir, config),
    JSON.stringify({ input, output: { path: out, defaultBanner: false, extension: { ".ts": ".ts" } }, plugins }),
  );
  const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return generated.stdout + generated.stderr;
}

let swaggerLog = "";

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "stubs.d.ts"), mswStub);
  copyFileSync(path.join(fixtures, "petstore.swagger.json"), path.join(dir, "petstore.swagger.json"));
  copyFileSync(path.join(fixtures, "petstore.swagger2openapi.json"), path.join(dir, "petstore.openapi.json"));
  swaggerLog = generate("petstore.swagger.json", "swagger");
  generate("petstore.openapi.json", "openapi");
});

test("the Swagger 2.0 petstore is valid and generates with no spec problem, note or skipped operation", () => {
  const findings = swaggerLog.split("\n").filter((line) => /^(warning|note|error):/.test(line));
  assert.deepEqual(
    findings.filter((line) => !/^warning: the client has no encoder for application\/xml/.test(line)),
    ["X-Expires-After", "X-Rate-Limit"].map(
      (header) => `warning: the ${header} header of the 200 response of loginUser has no example, so handlers don't set it`,
    ),
  );
  assert.doesNotMatch(swaggerLog, /skipped/);
  const validated = spawnSync(process.execPath, [cli, "validate", "petstore.swagger.json"], { cwd: dir, encoding: "utf8" });
  assert.equal(validated.status, 0, validated.stderr);
  assert.match(validated.stdout, /petstore\.swagger\.json is valid/);
  assert.doesNotMatch(validated.stderr, /^(note|error):/m);
});

test("every plugin writes the same files for the Swagger 2.0 petstore as for its OpenAPI 3.0 conversion", () => {
  const swagger = files(path.join(dir, "swagger"));
  assert.deepEqual(swagger, files(path.join(dir, "openapi")));
  assert.ok(swagger.length > 5, swagger.join(", "));
  for (const file of swagger) {
    assert.equal(
      readFileSync(path.join(dir, "swagger", file), "utf8"),
      readFileSync(path.join(dir, "openapi", file), "utf8"),
      file,
    );
  }
});

test("every plugin's output for the Swagger 2.0 petstore type-checks under tsc --strict with no unused locals or parameters", () => {
  for (const file of files(path.join(dir, "swagger"))) {
    const full = path.join(dir, "swagger", file);
    writeFileSync(full, readFileSync(full, "utf8").replace("// @ts-nocheck\n", ""));
  }
  writeFileSync(
    path.join(dir, "calls.mts"),
    `import { addPet, findPetsByStatus, uploadFile, updatePetWithForm } from "./swagger/clients/index.ts";
import { createPet } from "./swagger/factories.ts";
import { petSchema } from "./swagger/zod.ts";
import type { Pet } from "./swagger/types.ts";
export async function calls(): Promise<Pet[] | string> {
  await addPet({ body: petSchema.parse(createPet()) });
  await uploadFile({ path: { petId: 1 }, body: { file: new Blob(["x"]), additionalMetadata: "a" } });
  await updatePetWithForm({ path: { petId: 1 }, body: { name: "rex" } });
  return (await findPetsByStatus({ query: { status: ["available", "sold"] } })).data;
}
`,
  );
  const result = spawnSync(
    tsc,
    [
      "--noEmit", "--strict", "--noUnusedLocals", "--noUnusedParameters",
      "--module", "nodenext", "--moduleResolution", "nodenext",
      "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions",
      "--skipLibCheck", "--pretty", "false", "--types", "node",
      "stubs.d.ts", "calls.mts", ...files(path.join(dir, "swagger")).map((file) => path.join("swagger", file)),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});

test("a shared response generates like one inlined with the operation's produces, and findings name the definitions", () => {
  const schema = { type: "object", properties: { a: { type: "string" } } };
  writeFileSync(
    path.join(dir, "shared.json"),
    JSON.stringify({
      swagger: "2.0",
      info: { title: "t", version: "1" },
      produces: ["application/json"],
      responses: { R: { description: "r", schema: { type: "string" } } },
      paths: {
        "/text": { get: { operationId: "text", produces: ["text/plain"], responses: { "200": { $ref: "#/responses/R" } } } },
      },
      definitions: { foo_bar: schema, FooBar: schema },
    }),
  );
  writeFileSync(
    path.join(dir, "inlined.json"),
    JSON.stringify({
      openapi: "3.0.0",
      info: { title: "t", version: "1" },
      paths: {
        "/text": { get: { operationId: "text", responses: { "200": { description: "r", content: { "text/plain": { schema: { type: "string" } } } } } } },
      },
      components: {
        schemas: { foo_bar: schema, FooBar: schema },
        responses: { R: { description: "r", content: { "application/json": { schema: { type: "string" } } } } },
      },
    }),
  );
  generate("shared.json", "shared");
  generate("inlined.json", "inlined");
  const written = files(path.join(dir, "shared"));
  assert.deepEqual(written, files(path.join(dir, "inlined")));
  for (const file of written) {
    assert.equal(readFileSync(path.join(dir, "shared", file), "utf8"), readFileSync(path.join(dir, "inlined", file), "utf8"), file);
  }
  const validated = spawnSync(process.execPath, [cli, "validate", "shared.json"], { cwd: dir, encoding: "utf8" });
  assert.match(validated.stderr, /\(at definitions\.(FooBar|foo_bar)\)/);
  assert.doesNotMatch(validated.stderr, /components/);
});
