import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const petstore = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "petstore.openapi.yaml");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const edgeSpec = `
openapi: 3.0.3
info: { title: edges, version: "1" }
paths:
  /files/{name}:
    get:
      operationId: getFile
      parameters:
        - { name: name, in: path, required: true, schema: { type: string } }
      responses:
        "200": { description: ok }
  /lists/{ids}/{filter}:
    get:
      operationId: getList
      parameters:
        - { name: ids, in: path, required: true, style: label, schema: { type: array, items: { type: integer } } }
        - name: filter
          in: path
          required: true
          content: { application/json: { schema: { type: object, additionalProperties: true } } }
        - name: where
          in: query
          content: { application/json: { schema: { type: object, additionalProperties: true } } }
        - name: X-Trace
          in: header
          content: { application/json: { schema: { type: object, additionalProperties: true } } }
        - { name: session, in: cookie, schema: { type: string } }
        - { name: ids_c, in: cookie, schema: { type: array, items: { type: integer } } }
        - { name: flat, in: cookie, explode: false, schema: { type: array, items: { type: integer } } }
        - name: prefs
          in: cookie
          content: { application/json: { schema: { type: object, additionalProperties: true } } }
      responses:
        "200": { description: ok }
  /only-default:
    get:
      operationId: getDefault
      responses:
        default:
          description: any
          content: { application/json: { schema: { $ref: "#/components/schemas/Thing" } } }
  /default-and-error:
    get:
      operationId: getDefaultAndError
      responses:
        "404":
          description: no
          content: { application/json: { schema: { type: string } } }
        default:
          description: any
          content: { application/json: { schema: { $ref: "#/components/schemas/Thing" } } }
  /range:
    get:
      operationId: getRange
      responses:
        2XX:
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Thing" } } }
  /unusual:
    get:
      operationId: getUnusual
      responses:
        "299":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/Thing" } } }
  /only-error:
    get:
      operationId: getOnlyError
      responses:
        "404":
          description: no
          content: { application/json: { schema: { type: string } } }
components:
  schemas:
    Thing: { type: object, required: [id], properties: { id: { type: integer } } }
`;

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

before(() => {
  copyFileSync(petstore, path.join(dir, "petstore.yaml"));
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  for (const [output, client] of [["gen", true], ["axiosGen", { transport: "axios" }]] as const) {
    const config = `${output}.config.json`;
    writeFileSync(
      path.join(dir, config),
      JSON.stringify({ input: "petstore.yaml", output: { path: output, extension: { ".ts": ".ts" } }, plugins: { ts: true, client } }),
    );
    const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.doesNotMatch(generated.stderr + generated.stdout, /skipped/);
  }
  writeFileSync(path.join(dir, "edges.yaml"), edgeSpec);
  for (const [output, transport] of [["edges", "fetch"], ["axiosEdges", "axios"]]) {
    writeFileSync(
      path.join(dir, `${output}.config.json`),
      JSON.stringify({
        input: "edges.yaml",
        output: { path: output, extension: { ".ts": ".ts" } },
        plugins: { ts: true, client: { transport, baseURL: "${process.env.SPECMINT_TEST_API}/v1" } },
      }),
    );
    const edges = spawnSync(process.execPath, [cli, "--config", `${output}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(edges.status, 0, edges.stderr);
  }
  for (const file of ["gen", "axiosGen", "edges", "axiosEdges"].flatMap((output) => tsFiles(path.join(dir, output)))) {
    writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
  }
});

const callSite = `
import { findPetsByTags, getInventory, getPetById, getUserByName, isResponseError } from "./gen/clients/index.ts";
import type { GetPetByIdResponses, Pet, PetNotFound } from "./gen/types.ts";

type IsAny<T> = 0 extends 1 & T ? true : false;

export async function calls(): Promise<void> {
  const found = await getPetById({ path: { petId: 1 } });
  if (found.contentType === "application/json") {
    const pet: Pet = found.data;
    const status: 200 = found.status;
    void pet;
    void status;
  } else {
    const xml: string = found.data;
    void xml;
  }
  const dataIsTyped: IsAny<typeof found.data> = false;
  void dataIsTyped;

  const pet: Pet | string = await getPetById({ path: { petId: 1 } }).unwrap();
  void pet;

  const result = await getPetById({ path: { petId: 2 }, throwOnError: false });
  if (result.status === 404) {
    const missing: PetNotFound | { status: number; statusText: string } = result.error;
    void missing;
  }

  const pets: Pet[] = (await findPetsByTags({ query: { tags: ["a", "b"] } })).data;
  const inventory: Record<string, number> = (await getInventory()).data;
  await getUserByName({ path: { username: "ada" }, headers: { "X-Request-Id": "1" } });
  void pets;
  void inventory;

  try {
    await getPetById({ path: { petId: 3 } });
  } catch (error) {
    if (isResponseError<GetPetByIdResponses>(error) && error.status === 404) {
      const body: PetNotFound | { status: number; statusText: string } = error.data;
      void body;
    }
  }

  // @ts-expect-error
  await getPetById();
  // @ts-expect-error
  await getPetById({ path: { petId: "1" } });
  // @ts-expect-error
  await getUserByName({ path: { username: "ada" } });
  // @ts-expect-error
  await findPetsByTags({ query: { tags: [1] } });
}
`;

const edgeCallSite = `
import { getDefault, getDefaultAndError, getOnlyError, getRange, getUnusual } from "./edges/clients/index.ts";
import type { Thing } from "./edges/types.ts";

type IsAny<T> = 0 extends 1 & T ? true : false;
type IsNever<T> = [T] extends [never] ? true : false;
type IsUnknown<T> = unknown extends T ? (IsAny<T> extends true ? false : true) : false;

export async function calls(): Promise<void> {
  const fallback: Thing = (await getDefault()).data;
  const withError: Thing = (await getDefaultAndError()).data;
  const range: Thing = (await getRange()).data;
  const unusual: Thing = (await getUnusual()).data;
  const unwrapped: Thing = await getDefault().unwrap();
  const never: IsNever<typeof unwrapped> = false;

  const lenient = await getDefault({ throwOnError: false });
  if (lenient.error === undefined) {
    const thing: Thing = lenient.data;
    void thing;
  }

  const onlyError = (await getOnlyError()).data;
  const unknownData: IsUnknown<typeof onlyError> = true;

  void [fallback, withError, range, unusual, never, unknownData];
}
`;

test("the generated petstore client and a call site type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "check.mts"), callSite);
  writeFileSync(path.join(dir, "axios-check.mts"), callSite.replaceAll("./gen/", "./axiosGen/"));
  writeFileSync(path.join(dir, "edges.mts"), edgeCallSite);
  writeFileSync(path.join(dir, "axios-edges.mts"), edgeCallSite.replaceAll("./edges/", "./axiosEdges/"));
  for (const [check, root] of [["check.mts", "gen"], ["axios-check.mts", "axiosGen"], ["edges.mts", "edges"], ["axios-edges.mts", "axiosEdges"]]) {
    typeCheck(check, root);
  }
});

function typeCheck(check: string, root: string): void {
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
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
      check,
      ...tsFiles(path.join(dir, root)),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

type Seen = { method: string; url: string; headers: Record<string, string | string[] | undefined> };

for (const output of ["gen", "axiosGen"]) {
  test(`a generated GET function sends the path, query and headers and returns the parsed response (${output})`, async () => {
    const seen: Seen[] = [];
    const server = createServer((request, response) => {
      seen.push({ method: request.method ?? "", url: request.url ?? "", headers: request.headers });
      if (request.url === "/api/pet/2") {
        response.writeHead(404, { "content-type": "application/json" });
        response.end(JSON.stringify({ code: 404, message: "no pet 2" }));
        return;
      }
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify(request.url?.startsWith("/api/pet/findByTags") ? [{ name: "Rex", photoUrls: [] }] : { id: 1, name: "Rex", photoUrls: [] }));
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    after(() => server.close());
    const { port } = server.address() as AddressInfo;

    const generated = await import(pathToFileURL(path.join(dir, output, "clients", "index.ts")).href);
    generated.client.setConfig({ baseURL: `http://127.0.0.1:${port}/api/` });

    const found = await generated.getPetById({ path: { petId: 1 } });
    assert.equal(found.status, 200);
    assert.deepEqual(found.data, { id: 1, name: "Rex", photoUrls: [] });
    assert.equal(found.error, undefined);
    assert.equal(found.contentType, "application/json");
    assert.equal(found.headers.get("content-type"), "application/json");

    const tagged = await generated.findPetsByTags({ query: { tags: ["a b", "c/d"], page: "2" } });
    assert.deepEqual(tagged.data, [{ name: "Rex", photoUrls: [] }]);

    await generated.loginUser({ query: { username: "ada lovelace", password: undefined } });
    await generated.getUserByName({ path: { username: "ada/l" }, headers: { "X-Request-Id": "abc" } });

    const missing = await generated.getPetById({ path: { petId: 2 }, throwOnError: false });
    assert.equal(missing.status, 404);
    assert.equal(missing.data, undefined);
    assert.deepEqual(missing.error, { code: 404, message: "no pet 2" });

    await assert.rejects(generated.getPetById({ path: { petId: 2 } }), (error: Error & { status?: number; data?: unknown }) => {
      assert.equal(generated.isResponseError(error), true);
      assert.equal(error.status, 404);
      assert.deepEqual(error.data, { code: 404, message: "no pet 2" });
      assert.match(error.message, /^GET http:\/\/127\.0\.0\.1:\d+\/api\/pet\/2 failed with status 404/);
      return true;
    });

    assert.deepEqual(
      seen.map(({ method, url }) => `${method} ${url}`),
      [
        "GET /api/pet/1",
        "GET /api/pet/findByTags?tags=a%20b&tags=c/d&page=2",
        "GET /api/user/login?username=ada%20lovelace",
        "GET /api/user/ada%2Fl",
        "GET /api/pet/2",
        "GET /api/pet/2",
      ],
    );
    assert.equal(seen[3].headers["x-request-id"], "abc");
  });
}

async function edgeClient(output: string): Promise<{ api: any; seen: Seen[] }> {
  const seen: Seen[] = [];
  const server = createServer((request, response) => {
    seen.push({ method: request.method ?? "", url: request.url ?? "", headers: request.headers });
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ id: 1 }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  after(() => server.close());
  const { port } = server.address() as AddressInfo;
  process.env.SPECMINT_TEST_API = `http://127.0.0.1:${port}`;
  const api = await import(`${pathToFileURL(path.join(dir, output, "clients", "index.ts")).href}`);
  return { api, seen };
}

for (const output of ["edges", "axiosEdges"]) {
  test(`parameters that cannot make a path throw, and content and cookie parameters are sent (${output})`, async () => {
    const { api, seen } = await edgeClient(output);

    for (const name of [undefined, null, "", ".", ".."]) {
      await assert.rejects(api.getFile({ path: { name } }), /path parameter name/i, String(name));
    }
    await assert.rejects(api.getFile({ path: { name: ".." }, throwOnError: false }), /dot segment/);
    await assert.rejects(api.getList({ path: { ids: [], filter: {} } }), /Missing path parameter ids/);
    assert.equal(seen.length, 0);

    await api.getFile({ path: { name: "a b/..?#" } });
    await api.getList({
      path: { ids: [1, 2], filter: { a: "b c" } },
      query: { where: { x: [1] } },
      headers: { "X-Trace": { id: "é" } },
      cookies: { session: "a b;c", ids_c: [3, 4], flat: [5, 6], prefs: { dark: true } },
    });

    assert.deepEqual(
      seen.map(({ url }) => url),
      [
        "/v1/files/a%20b%2F..%3F%23",
        `/v1/lists/.1,2/${encodeURIComponent('{"a":"b c"}')}?where=${encodeURIComponent('{"x":[1]}')}`,
      ],
    );
    assert.equal(seen[1].headers["x-trace"], '{"id":"\\u00e9"}');
    assert.equal(
      seen[1].headers.cookie,
      `session=a%20b%3Bc; ids_c=3; ids_c=4; flat=5,6; prefs=${encodeURIComponent('{"dark":true}')}`,
    );
  });
}

for (const output of ["gen", "axiosGen"]) {
  test(`path, query and header parameters follow the spec's style and explode (${output})`, async () => {
    const serializers = await import(pathToFileURL(path.join(dir, output, ".specmint", "serializers.ts")).href);
    const { serializePath, serializeQuery, serializeHeaders } = serializers;
    const cases: Array<[string, unknown, unknown]> = [
      [serializePath("/a/{id}", { id: 5 }), "/a/5", "simple primitive"],
      [serializePath("/a/{id}", { id: [3, 4] }), "/a/3,4", "simple array"],
      [serializePath("/a/{id}", { id: { r: 1, g: 2 } }), "/a/r,1,g,2", "simple object"],
      [serializePath("/a/{id}", { id: { r: 1, g: 2 } }, { id: { explode: true } }), "/a/r=1,g=2", "simple object exploded"],
      [serializePath("/a/{id}", { id: [3, 4] }, { id: { style: "label" } }), "/a/.3,4", "label array"],
      [serializePath("/a/{id}", { id: [3, 4] }, { id: { style: "label", explode: true } }), "/a/.3.4", "label array exploded"],
      [serializePath("/a/{id}", { id: 5 }, { id: { style: "matrix" } }), "/a/;id=5", "matrix primitive"],
      [serializePath("/a/{id}", { id: [3, 4] }, { id: { style: "matrix" } }), "/a/;id=3,4", "matrix array"],
      [serializePath("/a/{id}", { id: [3, 4] }, { id: { style: "matrix", explode: true } }), "/a/;id=3;id=4", "matrix array exploded"],
      [serializePath("/a/{id}", { id: { r: 1, g: 2 } }, { id: { style: "matrix", explode: true } }), "/a/;r=1;g=2", "matrix object exploded"],
      [serializeQuery({ ids: [3, 4] }), "ids=3&ids=4", "form array"],
      [serializeQuery({ ids: [3, 4] }, { ids: { explode: false } }), "ids=3,4", "form array not exploded"],
      [serializeQuery({ ids: [3, 4] }, { ids: { style: "spaceDelimited" } }), "ids=3%204", "space delimited"],
      [serializeQuery({ ids: [3, 4] }, { ids: { style: "pipeDelimited" } }), "ids=3%7C4", "pipe delimited"],
      [serializeQuery({ color: { r: 1, g: 2 } }), "r=1&g=2", "form object"],
      [serializeQuery({ color: { r: 1, g: 2 } }, { color: { explode: false } }), "color=r,1,g,2", "form object not exploded"],
      [serializeQuery({ color: { r: 1, g: { x: 2 } } }, { color: { style: "deepObject" } }), "color%5Br%5D=1&color%5Bg%5D%5Bx%5D=2", "deep object"],
      [serializeQuery({ q: "a&b c", skip: null }), "q=a%26b%20c", "encoding and nullish"],
      [serializeQuery({ url: "a/b?c" }, { url: { allowReserved: true } }), "url=a/b?c", "allow reserved"],
      [serializeHeaders({ "X-Ids": [1, 2], "X-Obj": { a: 1 } }), { "X-Ids": "1,2", "X-Obj": "a,1" }, "simple headers"],
      [serializeHeaders({ "X-Obj": { a: 1 } }, { "X-Obj": { explode: true } }), { "X-Obj": "a=1" }, "exploded header"],
    ];
    for (const [actual, expected, name] of cases) assert.deepEqual(actual, expected, String(name));
  });
}
