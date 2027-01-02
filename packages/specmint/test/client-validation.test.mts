import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, beforeEach, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-validation-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const spec = `
openapi: 3.0.3
info: { title: validated, version: "1" }
servers: [{ url: https://ignored.example.com }]
paths:
  /pets/{petId}:
    put:
      operationId: updatePet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer, minimum: 1 } }
        - { name: dryRun, in: query, schema: { type: boolean } }
        - { name: X-Trace, in: header, schema: { type: string, format: uuid } }
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Pet" } }
          multipart/form-data:
            schema:
              type: object
              required: [photo]
              properties: { photo: { type: string, format: binary } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
        "404":
          description: missing
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
        "5XX":
          description: broken
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Pet" } } } }
        "204": { description: none }
  /reports:
    head:
      operationId: headReports
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
    get:
      operationId: getReport
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Problem" } }
            application/xml: { schema: { $ref: "#/components/schemas/Problem" } }
            text/csv: {}
    delete:
      operationId: deleteReport
      responses:
        default:
          description: anything
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
  /node:
    get:
      operationId: getNode
      responses:
        "200":
          description: ok
          content: { application/xml: { schema: { $ref: "#/components/schemas/Problem" } } }
  /file:
    get:
      operationId: getFile
      responses:
        "200":
          description: ok
          content:
            application/octet-stream: { schema: { type: string, format: binary } }
  /avatar:
    get:
      operationId: getAvatar
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Problem" } }
            image/png: { schema: { type: string, format: binary } }
  /search:
    post:
      operationId: search
      parameters:
        - { name: term, in: query, required: true, schema: { type: string } }
        - { name: limit, in: query, schema: { type: integer } }
        - { name: sort, in: query, schema: { $ref: "#/components/schemas/Sort" } }
        - { name: order, in: query, schema: { type: string, enum: [up, down] } }
      requestBody:
        content:
          application/json: { schema: { $ref: "#/components/schemas/Search" } }
      responses:
        "204": { description: none }
components:
  schemas:
    Search:
      type: object
      required: [a]
      properties:
        a: { type: string }
        nested: { type: array, items: { $ref: "#/components/schemas/Problem" } }
        count: { type: number }
        sort: { $ref: "#/components/schemas/Sort" }
        order: { type: string, enum: [up, down] }
        more: { type: array, items: { $ref: "#/components/schemas/Search" } }
    Sort: { type: string, enum: [name, born] }
    Pet:
      type: object
      required: [id, name]
      properties:
        id: { type: integer, readOnly: true }
        name: { type: string, minLength: 1 }
        born: { type: string, format: date }
    Problem:
      type: object
      required: [message]
      properties: { message: { type: string } }
`;

const outputs = {
  full: { plugins: { ts: true, zod: true, client: { validator: "zod" } } },
  mini: { plugins: { ts: true, zod: { importPath: "zod/mini" }, client: { validator: "zod", throwOnErrorDefault: false } } },
  data: { plugins: { ts: true, zod: true, client: { validator: { response: "zod" }, returnType: "data" } } },
  coerce: { plugins: { ts: true, zod: { coercion: true }, client: { validator: "zod" } } },
  coerceMini: { plugins: { ts: true, zod: { coercion: true, importPath: "zod/mini" }, client: { validator: "zod" } } },
  coerceMiniCompiled: { plugins: { ts: true, zod: { coercion: true, mini: true, compile: { strict: true } }, client: { validator: "zod" } } },
  miniCompiled: { plugins: { ts: true, zod: { mini: true, compile: { strict: true }, typeGuards: true }, client: { validator: "zod" } } },
  request: { plugins: { ts: true, zod: true, client: { validator: { request: "zod", params: "zod" } } } },
} as const;

const transports = ["fetch", "axios"] as const;
type HttpTransport = (typeof transports)[number];

function folderOf(name: string, transport: HttpTransport): string {
  return transport === "fetch" ? name : `axios-${name}`;
}

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generate(name: string, config: object) {
  writeFileSync(
    path.join(dir, `${name}.config.json`),
    JSON.stringify({ input: "spec.yaml", output: { path: name, extension: { ".ts": ".ts" } }, ...config }),
  );
  return spawnSync(process.execPath, [cli, "--config", `${name}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
}

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "spec.yaml"), spec);
  const configs = Object.entries(outputs).flatMap(([name, { plugins }]) =>
    transports.map((transport) => [folderOf(name, transport), { plugins: { ...plugins, client: { transport, ...plugins.client } } }] as const),
  );
  for (const [name, config] of configs) {
    const generated = generate(name, config);
    assert.equal(generated.status, 0, generated.stderr);
    for (const file of tsFiles(path.join(dir, name))) {
      writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    }
  }
});

test("a validator without the zod plugin stops the run with a config error naming the fix", () => {
  const result = generate("nozod", { plugins: { ts: true, client: { validator: "zod" } } });
  assert.equal(result.status, 1);
  assert.match(
    result.stderr,
    /plugin\[client\]: needs the `zod` plugin, which is off\. Switch on `zod`, or set plugins\.client\.validator to false\./,
  );
});

const callSite = `
import { getNode, isValidationError, listPets, updatePet, ValidationError } from "./full/clients/index.ts";
import { updatePet as miniUpdatePet } from "./mini/clients/index.ts";
import { updatePet as dataUpdatePet } from "./data/clients/index.ts";
import { updatePet as requestUpdatePet } from "./request/clients/index.ts";
import type { EmptyErrorBody } from "./full/clients/index.ts";
import type { Pet, Problem } from "./full/types.ts";

export async function calls(): Promise<void> {
  const pet: Pet = await updatePet({ path: { petId: 1 }, body: { name: "Rex" } }).unwrap();
  const pets: Pet[] | undefined = (await listPets()).data;

  const lenient = await updatePet({ path: { petId: 1 }, body: { name: "Rex" }, throwOnError: false });
  if (lenient.error instanceof ValidationError) {
    const issues: { message: string; path: PropertyKey[] }[] = lenient.error.issues;
    void issues;
  } else if (lenient.status === 404) {
    const problem: Problem | EmptyErrorBody = lenient.error;
    void problem;
  }

  const mini = await miniUpdatePet({ path: { petId: 1 }, body: { name: "Rex" } });
  if (mini.error === undefined) {
    const ok: Pet = mini.data;
    void ok;
  } else if (isValidationError(mini.error)) {
    const status: number | undefined = mini.error.status;
    void status;
  }

  const body: Pet = await dataUpdatePet({ path: { petId: 1 }, body: { name: "Rex" } });
  const result = await requestUpdatePet({ path: { petId: 1 }, body: { name: "Rex" }, throwOnError: false });
  // @ts-expect-error
  const noInvalid: ValidationError = result.error;
  const node: string | undefined = (await getNode()).data;
  void [pet, pets, body, noInvalid, node];
}
`;

test("the generated clients, zod and zod/mini schemas and a call site type-check under tsc --strict --noUnusedLocals --noUnusedParameters", () => {
  writeFileSync(path.join(dir, "check.mts"), callSite);
  writeFileSync(path.join(dir, "axios-check.mts"), callSite.replaceAll('from "./', 'from "./axios-'));
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--noUnusedParameters",
      "--module", "nodenext",
      "--moduleResolution", "nodenext",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--allowImportingTsExtensions",
      "--verbatimModuleSyntax",
      "--erasableSyntaxOnly",
      "--skipLibCheck",
      "--pretty", "false",
      "--types", "node",
      "check.mts",
      "axios-check.mts",
      ...Object.keys(outputs).flatMap((name) => transports.flatMap((transport) => tsFiles(path.join(dir, folderOf(name, transport))))),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});

for (const type of ["enum", "constEnum", "asConst", "literal", "inlineLiteral"]) {
  test(`the clients and operation schemas type-check with ts enum.type ${type}`, () => {
    const name = `enum-${type}`;
    const generated = generate(name, { plugins: { ts: { enum: { type } }, zod: { coercion: true, inferred: true }, client: { validator: "zod" } } });
    assert.equal(generated.status, 0, generated.stderr);
    const files = tsFiles(path.join(dir, name));
    for (const file of files) writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    const result = spawnSync(
      tsc,
      ["--noEmit", "--strict", "--noUnusedLocals", "--noUnusedParameters", "--module", "nodenext", "--moduleResolution", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--pretty", "false", "--types", "node", ...files],
      { cwd: dir, encoding: "utf8" },
    );
    assert.equal(result.stdout + result.stderr, "");
  });
}

type Sent = { method: string; url: string; body: string };

const sent: Sent[] = [];
let reply: () => Response = () => new Response(null, { status: 204 });

const realFetch = globalThis.fetch;
before(() => {
  globalThis.fetch = async (input: RequestInfo | URL) => {
    const request = input as Request;
    sent.push({ method: request.method, url: request.url, body: await request.clone().text() });
    return reply();
  };
});
after(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  sent.length = 0;
  reply = json(200, { id: 1, name: "Rex" });
});

function json(status: number, body: unknown): () => Response {
  return () => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

async function load(name: keyof typeof outputs, transport: HttpTransport) {
  const api = await import(pathToFileURL(path.join(dir, folderOf(name, transport), "clients", "index.ts")).href);
  if (transport === "axios") api.getAxiosInstance().defaults.adapter = "fetch";
  api.client.setConfig({ baseURL: "https://stub.example.com" });
  return api;
}

type Invalid = { name: string; message: string; part: string; issues: { path: PropertyKey[] }[]; status?: number };

type Load = (name: keyof typeof outputs) => Promise<any>;

function testBoth(title: string, run: (load: Load, transport: HttpTransport) => Promise<void>): void {
  for (const transport of transports) test(`${title} (${transport})`, () => run((name) => load(name, transport), transport));
}

for (const name of ["full", "mini", "miniCompiled"] as const) {
  testBoth(`${name}: a bad request is rejected before fetch is called`, async (load) => {
    const api = await load(name);
    await assert.rejects(api.updatePet({ path: { petId: 0 }, body: { name: "Rex" } }), (error: Invalid) => {
      assert.equal(api.isValidationError(error), true);
      assert.equal(error.part, "path");
      assert.deepEqual(error.issues[0].path, ["petId"]);
      assert.match(error.message, /^The path of PUT \/pets\/\{petId\} is invalid: petId: /);
      return true;
    });
    await assert.rejects(api.updatePet({ path: { petId: 1 }, query: { dryRun: "yes" }, body: { name: "Rex" } }), (error: Invalid) => {
      assert.equal(error.part, "query");
      assert.deepEqual(error.issues[0].path, ["dryRun"]);
      return true;
    });
    await assert.rejects(api.updatePet({ path: { petId: 1 }, headers: { "X-Trace": "nope" }, body: { name: "Rex" } }), (error: Invalid) => {
      assert.equal(error.part, "headers");
      return true;
    });
    await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "" } }), (error: Invalid) => {
      assert.equal(error.part, "body");
      assert.deepEqual(error.issues[0].path, ["name"]);
      return true;
    });
    await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { photo: "not a blob" }, contentType: "multipart/form-data" }), (error: Invalid) => {
      assert.equal(error.part, "body");
      assert.deepEqual(error.issues[0].path, ["photo"]);
      return true;
    });
    assert.deepEqual(sent, []);
  });

  testBoth(`${name}: a valid round trip sends the request and returns the validated body`, async (load) => {
    const api = await load(name);
    const result = await api.updatePet({ path: { petId: 7 }, query: { dryRun: true }, body: { name: "Rex", born: "2020-01-02" } });
    assert.equal(result.status, 200);
    assert.deepEqual(result.data, { id: 1, name: "Rex" });
    await api.updatePet({ path: { petId: 7 }, body: { photo: new Blob(["x"]) }, contentType: "multipart/form-data" });
    reply = () => new Response(null, { status: 204 });
    assert.equal((await api.listPets()).status, 204);
    assert.deepEqual(
      sent.map(({ method, url }) => `${method} ${url}`),
      ["PUT https://stub.example.com/pets/7?dryRun=true", "PUT https://stub.example.com/pets/7", "GET https://stub.example.com/pets"],
    );
    assert.equal(sent[0].body, JSON.stringify({ name: "Rex", born: "2020-01-02" }));
  });
}

testBoth("an invalid response throws a ValidationError naming the status, path and message", async (load) => {
  const api = await load("full");
  reply = json(200, { id: "1", name: "Rex" });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } }), (error: Invalid) => {
    assert.equal(api.isValidationError(error), true);
    assert.equal(error.part, "response");
    assert.equal(error.status, 200);
    assert.deepEqual(error.issues[0].path, ["id"]);
    assert.match(error.message, /^The 200 response of PUT https:\/\/stub\.example\.com\/pets\/1 is invalid: id: /);
    return true;
  });
  reply = json(200, [{ id: 1, name: "Rex" }, { id: 2 }]);
  await assert.rejects(api.listPets(), (error: Invalid) => {
    assert.deepEqual(error.issues[0].path, [1, "name"]);
    assert.match(error.message, / is invalid: \[1\]\.name: /);
    return true;
  });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } }).unwrap(), (error: Invalid) => error.name === "ValidationError");
});

testBoth("an error body is checked against its status's schema, and a valid one still throws a ResponseError", async (load) => {
  const api = await load("full");
  reply = json(404, { message: "gone" });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } }), (error: { status: number }) => {
    assert.equal(api.isResponseError(error), true);
    assert.equal(error.status, 404);
    return true;
  });
  reply = json(503, { reason: "down" });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } }), (error: Invalid) => {
    assert.equal(error.part, "response");
    assert.equal(error.status, 503);
    return true;
  });
  reply = () => new Response(null, { status: 404, statusText: "Not Found" });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } }), (error: { status: number }) => api.isResponseError(error));
});

testBoth("without throwing, an invalid response comes back as the result's error", async (load) => {
  const api = await load("mini");
  reply = json(200, { id: 1 });
  const result = await api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } });
  assert.equal(result.status, 200);
  assert.equal(result.data, undefined);
  assert.equal(api.isValidationError(result.error), true);
  assert.deepEqual(result.error.issues[0].path, ["name"]);
});

testBoth("returnType data throws on an invalid response and returns it with throwOnError false", async (load) => {
  const api = await load("data");
  reply = json(200, { id: 1 });
  await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: "" } }), (error: Invalid) => error.part === "response");
  const full = await api.updatePet({ path: { petId: 1 }, body: { name: "" }, throwOnError: false });
  assert.equal(full.error.part, "response");
  assert.equal(sent.length, 2);
});

testBoth("request-only validation leaves responses unchecked, and a call can switch a part off", async (load) => {
  const api = await load("request");
  reply = json(200, { wrong: true });
  const result = await api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } });
  assert.deepEqual(result.data, { wrong: true });
  await assert.rejects(api.updatePet({ path: { petId: 0 }, body: { name: "Rex" } }), (error: Invalid) => error.part === "path");
  await api.updatePet({ path: { petId: 0 }, body: { name: "Rex" }, validators: { path: undefined } });
  assert.equal(sent.length, 2);
});

for (const name of ["full", "mini", "miniCompiled"] as const) {
  testBoth(`${name}: omitting a required body is rejected before fetch is called`, async (load) => {
    const api = await load(name);
    await assert.rejects(api.updatePet({ path: { petId: 1 } }), (error: Invalid) => {
      assert.equal(error.part, "body");
      assert.match(error.message, /^The body of PUT \/pets\/\{petId\} is invalid: the request body is required/);
      return true;
    });
    assert.deepEqual(sent, []);
    reply = () => new Response(null, { status: 204 });
    await api.search({ query: { term: "x" } });
    assert.equal(sent.length, 1);
  });

  testBoth(`${name}: a response is checked against the schema of its own content type`, async (load) => {
    const api = await load(name);
    const reply200 = (contentType: string, body: string) => () => new Response(body, { status: 200, headers: { "content-type": contentType } });
    const invalid = async () => (await api.getReport({ throwOnError: false })).error !== undefined;
    reply = reply200("application/json", '"oops"');
    assert.equal(await invalid(), true);
    reply = reply200("application/json; charset=utf-8", '{"message":"m"}');
    assert.equal(await invalid(), false);
    reply = reply200("application/xml", "<problem/>");
    assert.equal(await invalid(), false);
    reply = reply200("text/csv", "a,b");
    assert.equal(await invalid(), false);
  });

  testBoth(`${name}: an absent body is not validated where none can be sent`, async (load) => {
    const api = await load(name);
    const valid = async (call: Promise<{ error: unknown }>) => assert.equal(api.isValidationError((await call).error), false);
    reply = () => new Response(null, { status: 200, headers: { "content-type": "application/json" } });
    await valid(api.headReports({ throwOnError: false }));
    for (const status of [204, 205, 304]) {
      reply = () => new Response(null, { status });
      await valid(api.deleteReport({ throwOnError: false }));
    }
  });
}

for (const name of ["coerce", "coerceMini", "coerceMiniCompiled"] as const) {
  testBoth(`${name}: coercion never applies to the request that is checked`, async (load) => {
    const api = await load(name);
    const body = async (value: unknown) => assert.rejects(api.search({ query: { term: "x" }, body: value }), (error: Invalid) => error.part === "body");
    await body({ a: 1 });
    await body({ a: "x", count: "1" });
    await body({ a: "x", nested: [{ message: 1 }] });
    await body({ a: "x", more: [{ a: 1 }] });
    await assert.rejects(api.search({ query: { term: 1 } }), (error: Invalid) => error.part === "query");
    await assert.rejects(api.search({ query: { term: "x", limit: "1" } }), (error: Invalid) => error.part === "query");
    await assert.rejects(api.updatePet({ path: { petId: "1" }, body: { name: "Rex" } }), (error: Invalid) => error.part === "path");
    await assert.rejects(api.updatePet({ path: { petId: 1 }, body: { name: 1 } }), (error: Invalid) => error.part === "body");
    assert.deepEqual(sent, []);
  });

  testBoth(`${name}: coercion still applies to responses`, async (load) => {
    const api = await load(name);
    reply = json(200, { id: "1", name: 2 });
    assert.deepEqual((await api.updatePet({ path: { petId: 1 }, body: { name: "Rex" } })).data, { id: 1, name: "2" });
  });
}

const agreement = ["full", "mini"]
  .map((name) => {
    const zod = name === "full" ? "zod" : "zod/mini";
    const operations = ["ListPets", "GetNode", "GetFile", "GetReport", "GetAvatar"];
    const lower = (operation: string) => `${operation[0].toLowerCase()}${operation.slice(1)}`;
    return [
      `import type * as ${name}Zod from "${zod}";`,
      `import { ${operations.map((o) => `${lower(o)}ResponseSchema as ${name}${o}`).join(", ")} } from "./${name}/zod.ts";`,
      `import type { ${operations.map((o) => `${o}Response as ${name}${o}Type`).join(", ")} } from "./${name}/types.ts";`,
      ...operations.map((o) => `export const ${name}${o}Agrees: Same<${name}Zod.infer<typeof ${name}${o}>, ${name}${o}Type> = true;`),
    ].join("\n");
  })
  .join("\n");

test("each response type and its zod schema are assignable to each other for JSON, text, binary and mixed statuses", () => {
  writeFileSync(
    path.join(dir, "agreement.mts"),
    `type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
${agreement}
import { getAvatar, getFile, getReport } from "./full/clients/index.ts";
import type { Problem } from "./full/types.ts";
export async function read(): Promise<void> {
  const file: Blob | undefined = (await getFile()).data;
  const avatar: Problem | Blob | undefined = (await getAvatar()).data;
  const report: Problem | string | undefined = (await getReport()).data;
  void [file, avatar, report];
}
`,
  );
  const result = spawnSync(
    tsc,
    ["--noEmit", "--strict", "--module", "nodenext", "--moduleResolution", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--pretty", "false", "--types", "node", "agreement.mts"],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
});

test("faker and msw output type-checks for binary and mixed responses", () => {
  writeFileSync(
    path.join(dir, "msw.d.ts"),
    [
      "declare module 'msw' {",
      "  export type HttpHandler = { readonly info: object };",
      "  export type Info = { request: Request; params: Record<string, string | readonly string[] | undefined> };",
      "  type Method = (path: string, resolver: (info: Info) => Response | Promise<Response>) => HttpHandler;",
      "  export const http: { all: Method; get: Method; post: Method; put: Method; patch: Method; delete: Method; head: Method; options: Method };",
      "  type Json = string | number | boolean | null | undefined | Json[] | { [key: string]: Json };",
      "  export class HttpResponse extends Response {",
      "    constructor(body?: BodyInit | null, init?: ResponseInit);",
      "    static json<T>(body: T extends Blob ? never : T, init?: ResponseInit): HttpResponse;",
  "    static text(body?: string | null, init?: ResponseInit): HttpResponse;",
  "    static xml(body?: string | null, init?: ResponseInit): HttpResponse;",
  "    static html(body?: string | null, init?: ResponseInit): HttpResponse;",
      "  }",
      "  export function delay(ms?: number): Promise<void>;",
      "}",
      "",
    ].join("\n"),
  );
  for (const parser of ["data", "faker"]) {
    const name = `mock-${parser}`;
    const generated = generate(name, { plugins: { ts: true, faker: true, msw: { parser } } });
    assert.equal(generated.status, 0, generated.stderr);
    const files = tsFiles(path.join(dir, name));
    for (const file of files) writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    const result = spawnSync(
      tsc,
      ["--noEmit", "--strict", "--noUnusedLocals", "--noUnusedParameters", "--module", "esnext", "--moduleResolution", "bundler", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--skipLibCheck", "--pretty", "false", "--types", "", "msw.d.ts", ...files],
      { cwd: dir, encoding: "utf8" },
    );
    assert.equal(result.stdout + result.stderr, "");
  }
});
