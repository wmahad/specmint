import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-sdk-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const spec = `
openapi: 3.0.3
info: { title: sdk, version: "1" }
paths:
  /pets/{petId}:
    get:
      operationId: getPet
      tags: [pet, store]
      parameters: [{ name: petId, in: path, required: true, schema: { type: integer } }]
      responses:
        "200":
          description: ok
          headers: { X-Total: { schema: { type: integer } } }
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
        "404": { description: missing, content: { application/json: { schema: { type: string } } } }
  /pets:
    get:
      operationId: client
      tags: [Pet]
      responses: { "200": { description: ok, content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Pet" } } } } } }
    post:
      operationId: constructor
      tags: [constructor]
      requestBody: { required: true, content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } } }
      responses: { "204": { description: ok } }
  /health:
    get:
      operationId: health
      responses: { "200": { description: ok, content: { application/json: { schema: { type: object, properties: { up: { type: boolean } } } } } } }
components:
  schemas:
    Pet: { type: object, required: [id], properties: { id: { type: integer }, born: { type: string, format: date-time } } }
`;

const sdk = { name: "petStore" };
const flat = { name: "petStore", mode: "flat" };

const outputs: Record<string, { client: object; ts?: object; adapter?: object }> = {
  tag: { client: { sdk, baseURL: "https://default.test" } },
  axios: { client: { sdk, baseURL: "https://default.test", transport: "axios" } },
  flat: { client: { sdk: flat, returnType: "data", validator: "zod" } },
  file: { client: { sdk: flat, returnType: "plain", output: { path: "api/client.ts" } } },
  inline: { client: { sdk, validator: "zod" }, ts: { operations: "inline" }, adapter: { dateType: "date", integerType: "bigint" } },
  bare: { client: { sdk: { name: "root", naming: { groupName: { suffix: "" } } } } },
  custom: { client: { sdk, importPath: "../../custom.ts", returnType: "data" } },
};

const readme = readFileSync(path.join(packageDir, "..", "..", "README.md"), "utf8");
const documentedClient = readme.split("```ts\n").map((block) => block.split("```")[0]).find((block) => block.includes("export type Options<")) ?? "";

const customClient = `${documentedClient}
export type ClientConfig = { baseURL?: string };
export type ClientInstance = typeof client;
export const createClient =
  ({ baseURL = "" }: ClientConfig = {}): ClientInstance =>
  (config) =>
    client({ serverURL: baseURL, ...config });
`;

const callSite = `
import { PetClient, PetStore, createClient } from "./tag/index.ts";
import { PetStore as FlatStore } from "./flat/index.ts";
import { PetStore as FileStore, isResponseError } from "./file/index.ts";
import { PetStore as InlineStore } from "./inline/index.ts";
import { PetStore as CustomStore } from "./custom/index.ts";
import type { Pet } from "./tag/types.ts";

export async function calls(): Promise<void> {
  const api = new PetStore({ baseURL: "https://a.test", headers: { "X-App": "a" } });
  const found = await api.pet.getPet({ path: { petId: 1 }, client: createClient() });
  const pet: Pet = found.data;
  const total: string | null = found.headers.get("X-Total");
  const unwrapped: Pet = await new PetClient().getPet({ path: { petId: 1 } }).unwrap();
  const lenient = await api.pet.getPet({ path: { petId: 1 }, throwOnError: false });
  if (lenient.status === 404) {
    const error: string | object = lenient.error;
    void error;
  }
  const up: boolean | undefined = (await api.apiClient.health()).data.up;
  const list: Pet[] = await new FlatStore().client_2();
  const plain: Pet = (await new FileStore().getPet({ path: { petId: 1 } })).data;
  const born: Date | undefined = (await new InlineStore().pet.getPet({ path: { petId: 1 } })).data.born;
  const custom: Pet = await new CustomStore({ baseURL: "https://a.test" }).pet.getPet({ path: { petId: 1 } });
  // @ts-expect-error
  await api.pet.getPet();
  // @ts-expect-error
  new PetStore({ nope: true });
  void [pet, total, unwrapped, up, list, plain, born, custom, isResponseError];
}
`;

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

async function load(output: string): Promise<any> {
  return import(pathToFileURL(path.join(dir, output, "index.ts")).href);
}

type Seen = { url: string; headers: Record<string, string> };

function recorder(body: unknown): { seen: Seen[]; transport: (request: Seen) => Promise<{ request: Request; response: Response }> } {
  const seen: Seen[] = [];
  return {
    seen,
    transport: async ({ url, headers }) => {
      seen.push({ url, headers });
      return { request: new Request(url), response: Response.json(body) };
    },
  };
}

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "spec.yaml"), spec);
  writeFileSync(path.join(dir, "custom.ts"), customClient);
  for (const [output, { client, ts = {}, adapter = {} }] of Object.entries(outputs)) {
    writeFileSync(
      path.join(dir, `${output}.config.json`),
      JSON.stringify({
        input: "spec.yaml",
        adapter,
        output: { path: output, extension: { ".ts": ".ts" }, defaultBanner: false, barrel: { type: "named" } },
        plugins: { ts, zod: true, client },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--config", `${output}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
  }
});

test("classes in every mode, return type and output shape type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "check.mts"), callSite);
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--exactOptionalPropertyTypes",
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
      ...Object.keys(outputs).flatMap((output) => tsFiles(path.join(dir, output))),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});

for (const output of ["tag", "axios"]) {
  test(`each instance keeps its own base URL, headers and transport, and starts from the generated base URL (${output})`, async () => {
    const { PetStore, client } = await load(output);
    const a = recorder({ id: 1 });
    const b = recorder({ id: 2 });
    client.setConfig({ baseURL: "https://global.test", headers: { "X-App": "global" } });
    const first = new PetStore({ baseURL: "https://a.test", headers: { "X-App": "a" }, transport: a.transport });
    const second = new PetStore({ transport: b.transport });

    assert.deepEqual((await first.pet.getPet({ path: { petId: 1 } })).data, { id: 1 });
    assert.deepEqual(await second.pet.getPet({ path: { petId: 2 } }).unwrap(), { id: 2 });
    await second.apiClient.health();

    assert.deepEqual(a.seen, [{ url: "https://a.test/pets/1", headers: { "x-app": "a" } }]);
    assert.deepEqual(b.seen, [
      { url: "https://default.test/pets/2", headers: {} },
      { url: "https://default.test/health", headers: {} },
    ]);
  });
}

test("a call's own client wins over the instance's", async () => {
  const { PetClient, createClient } = await load("tag");
  const own = recorder({ id: 1 });
  const other = recorder({ id: 9 });
  const api = new PetClient({ transport: own.transport });
  const result = await api.getPet({ path: { petId: 9 }, client: createClient({ baseURL: "https://other.test", transport: other.transport }) });
  assert.deepEqual(result.data, { id: 9 });
  assert.deepEqual([own.seen.length, other.seen[0].url], [0, "https://other.test/pets/9"]);
});

test("a flat class resolves to the body and validates it, and one file works without a barrel", async () => {
  const flatModule = await load("flat");
  const good = new flatModule.PetStore({ baseURL: "https://a.test", transport: recorder([{ id: 1 }]).transport });
  assert.deepEqual(await good.client_2(), [{ id: 1 }]);
  const bad = new flatModule.PetStore({ baseURL: "https://a.test", transport: recorder([{ id: "no" }]).transport });
  await assert.rejects(bad.client_2(), (error) => flatModule.isValidationError(error));

  const file = await import(pathToFileURL(path.join(dir, "file", "api", "client.ts")).href);
  const api = new file.PetStore({ baseURL: "https://a.test", transport: recorder({ up: true }).transport });
  assert.deepEqual((await api.health()).data, { up: true });
});

test("classes over a client module of your own build their client with its createClient", async (t) => {
  const urls: string[] = [];
  t.mock.method(globalThis, "fetch", async (url: string) => {
    urls.push(url);
    return Response.json({ id: 1 });
  });
  const { PetStore } = await load("custom");
  assert.deepEqual(await new PetStore({ baseURL: "https://a.test" }).pet.getPet({ path: { petId: 1 } }), { id: 1 });
  await new PetStore({ baseURL: "https://b.test" }).constructor_2.constructor_2({ body: { id: 1 } });
  assert.deepEqual(urls, ["https://a.test/pets/1", "https://b.test/pets"]);
});
