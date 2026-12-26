import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { IncomingMessage, Server } from "node:http";
import type { AddressInfo } from "node:net";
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
  "  }",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const mswRuntime = [
  "export class HttpResponse extends Response {",
  "  static json(body, init) { return new HttpResponse(JSON.stringify(body), init); }",
  "}",
  "const route = (method) => (path, resolver) => ({ info: { method, path }, resolver });",
  "export const http = { all: route('all'), get: route('get'), post: route('post'), put: route('put'), patch: route('patch'), delete: route('delete'), head: route('head'), options: route('options') };",
  "export async function delay() {}",
  "",
].join("\n");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-type-mapping-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(path.join(dir, "stubs.d.ts"), mswStub);

const specs = readdirSync(fixtures).filter((file) => file.endsWith(".openapi.yaml") && file !== "broken.openapi.yaml");

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function typecheck(files: string[]): void {
  const checked = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--noUnusedParameters",
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      "--allowImportingTsExtensions",
      path.join(dir, "stubs.d.ts"),
      ...files,
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
  assert.equal(checked.status, 0);
}

function generate(project: string, adapter: object, plugins: object = { ts: true, faker: true, msw: { parser: "faker" }, zod: true, client: true }): string {
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      adapter,
      plugins,
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return generated.stdout + generated.stderr;
}

const settings: [string, object][] = [
  ["dateType date", { dateType: "date" }],
  ["integerType bigint", { integerType: "bigint" }],
  ["unknownType unknown", { unknownType: "unknown" }],
  ["emptySchemaType unknown", { emptySchemaType: "unknown" }],
  ["contentType application/json", { contentType: "application/json" }],
  ["enums root", { enums: "root" }],
  ["pathParamsCasing camelcase", { pathParamsCasing: "camelcase" }],
  [
    "every setting together",
    { dateType: "date", integerType: "bigint", unknownType: "unknown", emptySchemaType: "any", contentType: "application/json", enums: "root", pathParamsCasing: "camelcase" },
  ],
];

for (const [label, adapter] of settings) {
  test(`every fixture with adapter ${label} and every plugin passes tsc --strict --noUnusedLocals --noUnusedParameters`, () => {
    const files: string[] = [];
    for (const spec of specs) {
      const project = path.join(dir, label.replace(/\W+/g, "-"), spec.replace(/\.openapi\.yaml$/, ""));
      mkdirSync(project, { recursive: true });
      copyFileSync(path.join(fixtures, spec), path.join(project, "spec.yaml"));
      generate(project, adapter);
      files.push(...tsFiles(path.join(project, "gen")));
    }
    typecheck(files);
  });
}

const runtimeSpec = (port: number) => `
openapi: 3.0.3
info: { title: runtime, version: "1" }
servers:
  - url: http://{host}:{port}/api
    variables:
      host: { default: localhost }
      port: { default: "1" }
paths:
  /pets/{pet_id}:
    get:
      operationId: getPet
      parameters:
        - { name: pet_id, in: path, required: true, schema: { type: integer, format: int64 } }
        - { name: since, in: query, schema: { type: string, format: date-time } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
        default:
          description: error
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /pets:
    post:
      operationId: addPet
      requestBody:
        required: true
        content:
          application/xml: { schema: { type: string } }
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
      responses:
        "201":
          description: made
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
components:
  schemas:
    Pet:
      type: object
      required: [id, born, friends]
      properties:
        id: { type: integer, format: int64 }
        count: { type: integer, format: int32 }
        born: { type: string, format: date-time }
        day: { type: string, format: date }
        friends: { type: array, items: { $ref: "#/components/schemas/Pet" } }
    Problem:
      type: object
      properties:
        at: { type: string, format: date-time }
# port ${port}
`;

type Seen = { url: string; contentType: string | undefined; body: string };

async function listen(reply: (request: IncomingMessage, body: string) => { status: number; body: string }): Promise<{ server: Server; port: number; seen: Seen[] }> {
  const seen: Seen[] = [];
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (chunk: Buffer) => (body += chunk.toString("utf8")));
    request.on("end", () => {
      seen.push({ url: request.url ?? "", contentType: request.headers["content-type"], body });
      const answer = reply(request, body);
      response.writeHead(answer.status, { "content-type": "application/json" });
      response.end(answer.body);
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { server, port: (server.address() as AddressInfo).port, seen };
}

function runtimeProject(label: string, port: number): string {
  const project = path.join(dir, `runtime-${label}`);
  mkdirSync(path.join(project, "node_modules", "msw"), { recursive: true });
  writeFileSync(path.join(project, "node_modules", "msw", "package.json"), JSON.stringify({ name: "msw", type: "module", main: "index.js" }));
  writeFileSync(path.join(project, "node_modules", "msw", "index.js"), mswRuntime);
  writeFileSync(path.join(project, "spec.yaml"), runtimeSpec(port));
  return project;
}

const big = "9007199254740993";
const petJson = `{"id":${big},"count":2,"born":"2024-01-02T03:04:05.000Z","day":"2024-01-02","friends":[{"id":7,"born":"2023-05-06T07:08:09.000Z","friends":[]}]}`;

test("dateType date, integerType bigint, server and camelCase path params hold at runtime in every plugin", async () => {
  const { server, port, seen } = await listen((request) =>
    request.method === "GET" && request.url?.startsWith("/api/pets/404")
      ? { status: 500, body: `{"at":"2024-02-03T00:00:00.000Z"}` }
      : { status: request.method === "POST" ? 201 : 200, body: petJson },
  );
  try {
    const project = runtimeProject("dates", port);
    const output = generate(project, {
      dateType: "date",
      integerType: "bigint",
      pathParamsCasing: "camelcase",
      server: { variables: { host: "127.0.0.1", port: String(port) } },
    });
    assert.doesNotMatch(output, /error/i);
    typecheck(tsFiles(path.join(project, "gen")));
    const load = (file: string) => import(pathToFileURL(path.join(project, "gen", file)).href);

    const clients = await load("clients/index.ts");
    const since = new Date("2024-03-04T05:06:07.000Z");
    const got = await clients.getPet({ path: { petId: 5n }, query: { since } });
    assert.equal(seen[0].url, `/api/pets/5?since=${encodeURIComponent(since.toISOString())}`);
    assert.ok(got.data.born instanceof Date);
    assert.equal(got.data.born.toISOString(), "2024-01-02T03:04:05.000Z");
    assert.equal(typeof got.data.id, "bigint");
    assert.equal(got.data.day, "2024-01-02");
    assert.equal(got.data.count, 2);
    assert.ok(got.data.friends[0].born instanceof Date);
    assert.equal(got.data.friends[0].id, 7n);

    const failed = await clients.getPet({ path: { petId: 404n }, throwOnError: false });
    assert.ok(failed.error.at instanceof Date);

    const made = await clients.addPet({ body: { id: BigInt(big), born: since, friends: [] } });
    assert.equal(seen[2].contentType, "application/json");
    assert.equal(seen[2].body, `{"id":${big},"born":"2024-03-04T05:06:07.000Z","friends":[]}`);
    assert.ok(made.data.born instanceof Date);

    const zod = await load("zod.ts");
    const parsed = zod.petSchema.parse(JSON.parse(petJson));
    assert.ok(parsed.born instanceof Date);
    assert.equal(typeof parsed.id, "bigint");
    assert.equal(parsed.day, "2024-01-02");
    assert.throws(() => zod.petSchema.parse({ ...JSON.parse(petJson), born: "not a date" }));

    const factories = await load("factories.ts");
    const pet = factories.createPet();
    assert.ok(pet.born instanceof Date);
    assert.equal(typeof pet.id, "bigint");
    assert.equal(typeof pet.day, "string");

    const handlers = await load("handlers.ts");
    assert.equal(handlers.getPetHandler.path, `http://127.0.0.1:${port}/api/pets/:petId`);
    const response: Response = handlers.getPetHandler.response[200]({ id: BigInt(big), born: since, friends: [] });
    assert.equal(response.headers.get("content-type"), "application/json");
    assert.equal(await response.text(), `{"id":${big},"born":"2024-03-04T05:06:07.000Z","friends":[]}`);
  } finally {
    server.close();
  }
});

test("by default dates stay strings and int64 stays a number at runtime", async () => {
  const { server, port } = await listen(() => ({ status: 200, body: petJson.replace(big, "12") }));
  try {
    const project = runtimeProject("defaults", port);
    generate(project, {});
    typecheck(tsFiles(path.join(project, "gen")));
    const clients = await import(pathToFileURL(path.join(project, "gen", "clients", "index.ts")).href);
    const got = await clients.getPet({ baseURL: `http://127.0.0.1:${port}/api`, path: { pet_id: 5 } });
    assert.equal(got.data.born, "2024-01-02T03:04:05.000Z");
    assert.equal(got.data.id, 12);
    const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
    assert.equal(typeof factories.createPet().born, "string");
  } finally {
    server.close();
  }
});

test("contentType picks the media type the client sends", async () => {
  const { server, port, seen } = await listen(() => ({ status: 201, body: petJson }));
  try {
    const project = runtimeProject("content-type", port);
    generate(project, { contentType: "application/xml", server: { variables: { host: "127.0.0.1", port: String(port) } } }, { ts: true, client: true });
    typecheck(tsFiles(path.join(project, "gen")));
    const clients = await import(pathToFileURL(path.join(project, "gen", "clients", "index.ts")).href);
    await clients.addPet({ body: "<pet/>" });
    assert.equal(seen[0].contentType, "application/xml");
    assert.equal(seen[0].body, "<pet/>");
  } finally {
    server.close();
  }
});

test("a server index or variable the spec does not declare fails the run", () => {
  const project = runtimeProject("bad-server", 1);
  for (const [server, message] of [
    [{ index: 3 }, /adapter\.server\.index: 3 is out of range/],
    [{ variables: { region: "eu" } }, /adapter\.server\.variables\.region/],
  ] as const) {
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({ input: "spec.yaml", output: { path: "gen" }, adapter: { server }, plugins: { ts: true, client: true } }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.notEqual(generated.status, 0);
    assert.match(generated.stderr, message);
  }
});
