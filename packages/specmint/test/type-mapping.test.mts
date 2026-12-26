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
  "    static text(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static xml(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static html(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "  }",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const mswRuntime = [
  "export class HttpResponse extends Response {",
  "  static json(body, init) { return new HttpResponse(JSON.stringify(body), init); }",
  "  static text(body, init) { return new HttpResponse(body, init); }",
  "  static xml(body, init) { return new HttpResponse(body, init); }",
  "  static html(body, init) { return new HttpResponse(body, init); }",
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

function testBoth(title: string, run: (transport: "fetch" | "axios") => Promise<void>): void {
  for (const transport of ["fetch", "axios"] as const) test(`${title} (${transport})`, () => run(transport));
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

const hasSource = (() => {
  let seen = false;
  JSON.parse("1", (_key, value: unknown, context?: { source?: string }) => {
    seen = context?.source === "1";
    return value;
  });
  return seen;
})();

const big = "9007199254740993";
const petJson = `{"id":${big},"count":2,"born":"2024-01-02T03:04:05.000Z","day":"2024-01-02","friends":[{"id":7,"born":"2023-05-06T07:08:09.000Z","friends":[]}]}`;

testBoth("dateType date, integerType bigint, server and camelCase path params hold at runtime in every plugin", async (transport) => {
  const { server, port, seen } = await listen((request) =>
    request.method === "GET" && request.url?.startsWith("/api/pets/404")
      ? { status: 500, body: `{"at":"2024-02-03T00:00:00.000Z"}` }
      : { status: request.method === "POST" ? 201 : 200, body: petJson },
  );
  try {
    const project = runtimeProject(`dates-${transport}`, port);
    const output = generate(project, {
      dateType: "date",
      integerType: "bigint",
      pathParamsCasing: "camelcase",
      server: { variables: { host: "127.0.0.1", port: String(port) } },
    }, { ts: true, faker: true, msw: { parser: "faker" }, zod: true, client: { transport } });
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
    assert.equal(got.data.id, hasSource ? BigInt(big) : 9007199254740992n);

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

testBoth("by default dates stay strings and int64 stays a number at runtime", async (transport) => {
  const { server, port } = await listen(() => ({ status: 200, body: petJson.replace(big, "12") }));
  try {
    const project = runtimeProject(`defaults-${transport}`, port);
    generate(project, {}, { ts: true, faker: true, msw: { parser: "faker" }, zod: true, client: { transport } });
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

testBoth("contentType picks the media type the client sends", async (transport) => {
  const { server, port, seen } = await listen(() => ({ status: 201, body: petJson }));
  try {
    const project = runtimeProject(`content-type-${transport}`, port);
    generate(project, { contentType: "application/xml", server: { variables: { host: "127.0.0.1", port: String(port) } } }, { ts: true, client: { transport } });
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

const load = (project: string, file: string) => import(pathToFileURL(path.join(project, "gen", file)).href);

function specProject(label: string, spec: string): string {
  const project = runtimeProject(label, 1);
  writeFileSync(path.join(project, "spec.yaml"), spec);
  return project;
}

const unionSpec = (port: number) => `
openapi: 3.0.3
info: { title: unions, version: "1" }
servers: [{ url: "http://127.0.0.1:${port}" }]
paths:
  /pet:
    get:
      operationId: getPet
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Home" } } } }
  /plain:
    get:
      operationId: getPlain
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Plain" } } } }
components:
  schemas:
    Cat:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [cat, lion] }
        at: { type: string, format: date-time }
    Dog:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [dog, wolf] }
        at: { type: string }
    Home:
      type: object
      required: [pets]
      properties:
        pets:
          type: array
          items:
            oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }]
            discriminator: { propertyName: kind }
    Left:
      type: object
      properties:
        at: { type: string, format: date-time }
        both: { type: string, format: date-time }
        left: { type: integer, format: int64 }
        next: { $ref: "#/components/schemas/Plain" }
    Right:
      type: object
      properties:
        at: { type: string }
        both: { type: string, format: date-time }
        next: { $ref: "#/components/schemas/Plain" }
    Plain:
      anyOf: [{ $ref: "#/components/schemas/Left" }, { $ref: "#/components/schemas/Right" }]
`;

const everyPlugin = { ts: true, zod: true, client: true };

test("enums root keeps a multi-value discriminator tag parseable by zod", async () => {
  const project = specProject("tag-enums", unionSpec(1));
  generate(project, { enums: "root", dateType: "date" }, everyPlugin);
  typecheck(tsFiles(path.join(project, "gen")));
  const zod = await load(project, "zod.ts");
  const parsed = zod.homeSchema.parse({ pets: [{ kind: "lion", at: "2024-01-02T03:04:05Z" }, { kind: "wolf", at: "2024" }] });
  assert.ok(parsed.pets[0].at instanceof Date);
  assert.equal(parsed.pets[1].at, "2024");
  assert.equal(zod.homeSchema.safeParse({ pets: [{ kind: "cow" }] }).success, false);
});

testBoth("revivers follow the discriminator, and only convert what every member of another union agrees on", async (transport) => {
  const { server, port } = await listen((request) => ({
    status: 200,
    body: request.url === "/pet"
      ? `{"pets":[{"kind":"lion","at":"2024-01-02T03:04:05Z"},{"kind":"dog","at":"2024"}]}`
      : `{"at":"2024","both":"2024-01-02T03:04:05Z","left":5,"next":{"both":"2024-01-02T03:04:05Z","at":"2024"}}`,
  }));
  try {
    const project = specProject(`unions-${transport}`, unionSpec(port));
    const output = generate(project, { dateType: "date", integerType: "bigint", server: {} }, { ...everyPlugin, client: { transport } });
    assert.match(output, /`\(Left \| Right\)\.at`/);
    typecheck(tsFiles(path.join(project, "gen")));
    const clients = await load(project, "clients/index.ts");
    const pets = (await clients.getPet()).data.pets;
    assert.ok(pets[0].at instanceof Date);
    assert.equal(pets[1].at, "2024");
    const plain = (await clients.getPlain()).data;
    assert.equal(plain.at, "2024");
    assert.ok(plain.both instanceof Date);
    assert.equal(plain.left, 5n);
    assert.ok(plain.next.both instanceof Date);
    assert.equal(plain.next.at, "2024");
  } finally {
    server.close();
  }
});

const keysSpec = (port: number) => `
openapi: 3.0.3
info: { title: keys, version: "1" }
servers: [{ url: "http://127.0.0.1:${port}" }]
paths:
  /pets/{pet_id}:
    get:
      operationId: getPet
      parameters:
        - { name: pet_id, in: path, required: true, schema: { type: integer, format: int64 } }
        - { name: ids, in: query, schema: { type: array, items: { $ref: "#/components/schemas/Id" } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { big: { type: integer, format: int64 }, count: { type: integer }, extra: {} } } } } }
components:
  schemas:
    Id: { type: integer, format: int64 }
`;

testBoth("bigint parameters make serializable query keys, camelCase like the url, and large responses stay exact", async (transport) => {
  const body = `{"big":9007199254740993,"count":9007199254740993,"extra":[9007199254740993]}`;
  const { server, port, seen } = await listen(() => ({ status: 200, body }));
  try {
    const project = specProject(`keys-${transport}`, keysSpec(port));
    generate(project, { integerType: "bigint", pathParamsCasing: "camelcase", server: {} }, { ts: true, client: { transport }, reactQuery: { hooks: false } });
    typecheck(tsFiles(path.join(project, "gen")));
    const hooks = await load(project, "hooks/index.ts");
    const options = { path: { petId: 9007199254740993n }, query: { ids: [1n] } };
    assert.deepEqual(hooks.getPetQueryKey(options), [{ url: "/pets/:petId", params: { petId: "9007199254740993" } }, { ids: ["1"] }]);
    const { QueryClient } = await import("@tanstack/react-query");
    const queries = new QueryClient();
    const data = (await queries.fetchQuery(hooks.getPetQueryOptions(options))) as { big: bigint; count: number; extra: number[] };
    assert.equal(seen[0].url, "/pets/9007199254740993?ids=1");
    assert.deepEqual(queries.getQueryData(hooks.getPetQueryKey(options)), data);
    assert.equal(data.big, hasSource ? 9007199254740993n : 9007199254740992n);
    assert.equal(data.count, 9007199254740992);
    assert.deepEqual(data.extra, [9007199254740992]);
  } finally {
    server.close();
  }
});

const strictSpec = `
openapi: 3.0.3
info: { title: strict, version: "1" }
paths:
  /a:
    get:
      operationId: getA
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/A" } } } }
components:
  schemas:
    A:
      type: object
      required: [at, id]
      properties:
        at: { type: string, format: date-time }
        id: { type: integer, format: int64, minimum: 1 }
        maybe: { type: string, format: date-time, nullable: true }
`;

test("zod reads a date only from a string and a bigint only from a string or number", async () => {
  for (const mini of [false, true]) {
    const project = specProject(`strict-${mini}`, strictSpec);
    generate(project, { dateType: "date", integerType: "bigint" }, { ts: true, zod: { importPath: mini ? "zod/mini" : "zod" } });
    typecheck(tsFiles(path.join(project, "gen")));
    const { aSchema } = await load(project, "zod.ts");
    const at = "2024-01-02T03:04:05Z";
    for (const value of [{ at, id: 1 }, { at: new Date(0), id: "2", maybe: null }, { at, id: 3n }]) {
      const parsed = aSchema.safeParse(value);
      assert.equal(parsed.success, true, `mini=${mini} ${String(value.id)}`);
      assert.ok(parsed.data.at instanceof Date);
      assert.equal(typeof parsed.data.id, "bigint");
    }
    for (const value of [{ at: null, id: 1 }, { at: true, id: 1 }, { at: 0, id: 1 }, { at: "no", id: 1 }, { at, id: true }, { at, id: null }, { at, id: "" }, { at, id: 1.5 }, { at, id: 0 }, { id: 1 }]) {
      assert.equal(aSchema.safeParse(value).success, false, `mini=${mini} ${JSON.stringify(value)}`);
    }
  }
});

test("a server variable giving the default port leaves it out of the client and handler URLs", async () => {
  const project = specProject(
    "default-port",
    `
openapi: 3.0.3
info: { title: ports, version: "1" }
servers:
  - url: https://api.example.test:{port}/v1
    variables: { port: { default: "443" } }
paths:
  /a: { get: { operationId: getA, responses: { "200": { description: ok } } } }
`,
  );
  generate(project, { server: {} }, { ts: true, faker: true, client: true, msw: { parser: "faker" } });
  const handlers = await load(project, "handlers.ts");
  assert.equal(handlers.getAHandler.path, "https://api.example.test/v1/a");
  const clients = await load(project, "clients/index.ts");
  assert.equal(clients.client.getConfig().baseURL, "https://api.example.test/v1");
});

test("what generate changes is reported with validate false too", () => {
  const project = specProject(
    "unvalidated",
    `
openapi: 3.0.3
info: { title: quiet, version: "1" }
paths:
  /a/{a_b}/{aB}:
    post:
      operationId: getA
      parameters:
        - { name: a_b, in: path, required: true, schema: { type: string } }
        - { name: aB, in: path, required: true, schema: { type: string } }
      requestBody: { content: { application/xml: { schema: { type: string } } } }
      responses: { "204": { description: ok } }
`,
  );
  const output = generate(project, { validate: false, contentType: "application/json", pathParamsCasing: "camelcase" }, { ts: true });
  assert.match(output, /a_b/);
  assert.match(output, /adapter\.contentType/);
});

testBoth("client validation checks revived values, large integers included", async (transport) => {
  const { server, port } = await listen(() => ({ status: 200, body: `{"at":"2024-01-02T03:04:05Z","id":9007199254740993,"count":3}` }));
  try {
    const project = specProject(
      `validated-${transport}`,
      strictSpec
        .replace("info:", `servers: [{ url: "http://127.0.0.1:${port}" }]\ninfo:`)
        .replace("maybe: {", "count: { type: integer }\n        maybe: {"),
    );
    generate(project, { dateType: "date", integerType: "bigint", server: {} }, { ts: true, zod: true, client: { transport, validator: "zod" } });
    typecheck(tsFiles(path.join(project, "gen")));
    const clients = await load(project, "clients/index.ts");
    const { data } = await clients.getA();
    assert.ok(data.at instanceof Date);
    assert.equal(data.id, hasSource ? 9007199254740993n : 9007199254740992n);
    assert.equal(data.count, 3);
  } finally {
    server.close();
  }
});

const examplesSpec = `
openapi: 3.0.3
info: { title: examples, version: "1" }
paths:
  /pets:
    get:
      operationId: getPet
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet" }
              example: { id: 9007199254740993, born: "2020-01-02T03:04:05Z", seen: ["2021-01-01T00:00:00Z"] }
        default:
          description: error
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet" }
              example: { id: 1, born: "2020-01-02T03:04:05Z" }
  /born:
    get:
      operationId: getBorn
      responses:
        "200":
          description: ok
          content:
            text/plain:
              schema: { type: string, format: date-time }
              example: "2020-01-02T03:04:05Z"
  /count:
    get:
      operationId: getCount
      responses:
        "200":
          description: ok
          content:
            text/plain:
              schema: { type: integer, format: int64 }
              example: 12
components:
  schemas:
    Pet:
      type: object
      required: [id, born]
      properties:
        id: { type: integer, format: int64 }
        born: { type: string, format: date-time }
        seen: { type: array, items: { type: string, format: date-time } }
`;

for (const parser of ["data", "faker"]) {
  test(`handlers with the ${parser} parser send typed examples and bodies for dates and bigints`, async () => {
    const project = path.join(dir, `examples-${parser}`);
    mkdirSync(project, { recursive: true });
    writeFileSync(path.join(project, "spec.yaml"), examplesSpec);
    generate(project, { dateType: "date", integerType: "bigint" }, { ts: true, faker: true, msw: { parser } });
    typecheck(tsFiles(path.join(project, "gen")));

    const msw = path.join(project, "node_modules", "msw");
    mkdirSync(msw, { recursive: true });
    writeFileSync(path.join(msw, "package.json"), JSON.stringify({ type: "module", exports: "./index.js" }));
    writeFileSync(path.join(msw, "index.js"), mswRuntime);
    symlinkSync(path.join(packageDir, "node_modules", "@faker-js"), path.join(project, "node_modules", "@faker-js"), "dir");
    const handlers = await import(pathToFileURL(path.join(project, "gen", "handlers.ts")).href);
    const body = async (handler: () => { resolver: (info: object) => Promise<Response> }): Promise<string> =>
      (await handler().resolver({})).text();

    assert.equal(
      await body(handlers.getPetHandler),
      '{"id":9007199254740993,"born":"2020-01-02T03:04:05.000Z","seen":["2021-01-01T00:00:00.000Z"]}',
    );
    assert.match(await body(handlers.getBornHandler), /^2020-01-02T03:04:05(\.000)?Z$/);
    assert.equal(await body(handlers.getCountHandler), "12");
    assert.equal(
      await (await handlers.getBornHandler(new Date("2022-03-04T05:06:07Z")).resolver({})).text(),
      "2022-03-04T05:06:07.000Z",
    );
  });
}
