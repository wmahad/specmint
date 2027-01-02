import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { GlobalRegistrator } from "@happy-dom/global-registrator";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const petstore = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "petstore.openapi.yaml");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-runtimes-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const pagedHooks = {
  hooks: true,
  suspense: true,
  infinite: { queryParam: "status", initialPageParam: "available", getNextPageParam: "() => undefined" },
};

const outputs = {
  axios: { client: { transport: "axios", validator: "zod" } },
  custom: { client: { importPath: "../../client.ts", validator: "zod" }, reactQuery: { ...pagedHooks, output: { path: "api/hooks" } } },
  customData: { client: { importPath: "../../client.ts", returnType: "data" } },
  customPlain: { client: { importPath: "../../client.ts", returnType: "plain" } },
} as const;

const exactBigints = (() => {
  let source: string | undefined;
  JSON.parse("1", (_key, value: unknown, context?: { source?: string }) => {
    source = context?.source;
    return value;
  });
  return source === "1";
})();

const customClientPage = readFileSync(path.join(packageDir, "..", "..", "docs", "custom-client.md"), "utf8");
const documentedClient =
  customClientPage
    .split("```ts\n")
    .map((block) => block.split("```")[0])
    .find((block) => block.includes("export type Options<")) ?? "";

const documentedSpec = `
openapi: 3.0.3
info: { title: documented, version: "1" }
security: [{ key: [] }]
paths:
  /pet/{petId}:
    get:
      operationId: getPet
      parameters:
        - { name: petId, in: path, required: true, style: label, schema: { type: integer } }
        - { name: fields, in: query, explode: false, schema: { type: array, items: { type: string } } }
        - { name: X-Ids, in: header, explode: true, schema: { type: array, items: { type: string } } }
        - { name: session, in: cookie, explode: false, schema: { type: array, items: { type: string } } }
      responses:
        "200":
          description: ok
          headers: { X-Total: { schema: { type: integer } } }
          content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } }
        "404":
          description: missing
          content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } }
    post:
      operationId: updatePet
      servers: [{ url: https://other.test }]
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer } }
      requestBody:
        content:
          application/x-www-form-urlencoded:
            schema: { type: object, properties: { tags: { type: array, items: { type: string } } } }
            encoding: { tags: { style: pipeDelimited, explode: false } }
      responses: { "204": { description: none } }
    delete:
      operationId: refusePet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: integer } }
      responses: { "400": { description: bad } }
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: cursor, in: query, schema: { type: string } }
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { type: object, properties: { next: { type: string } } } } }
components:
  securitySchemes:
    key: { type: apiKey, in: header, name: X-API-Key }
  schemas:
    Pet:
      type: object
      required: [id]
      properties:
        id: { type: integer, format: int64 }
        born: { type: string, format: date-time }
    Problem: { type: object, required: [message], properties: { message: { type: string } } }
`;

const hooksFolder: Record<string, string> = { axios: "hooks", custom: "api/hooks" };

const customClient = `
type StandardResult = { readonly value: unknown; readonly issues?: undefined } | { readonly issues: ReadonlyArray<{ readonly message: string }> };
type StandardSchema = { readonly "~standard": { readonly validate: (value: unknown) => StandardResult | Promise<StandardResult> } };
type BySchema = StandardSchema | Record<string, StandardSchema>;

export type DataShape = { body?: unknown; cookies?: unknown; headers?: unknown; path?: unknown; query?: unknown };

export type Validators = {
  body?: BySchema;
  bodyRequired?: boolean;
  path?: StandardSchema;
  query?: StandardSchema;
  headers?: StandardSchema;
  cookies?: StandardSchema;
  responses?: Record<string, BySchema>;
};

type CallConfig = {
  baseURL?: string;
  signal?: AbortSignal;
  contentType?: string | { request?: string };
  styles?: { path?: object; query?: object; header?: object; cookie?: object; encodings?: object; body?: object };
  security?: unknown[];
  validators?: Validators;
};

export type RequestConfig = CallConfig & DataShape & { method: string; url: string; serverURL?: string; throwOnError?: boolean };

export type Options<TData extends DataShape, ThrowOnError extends boolean = true> = CallConfig &
  TData & { client?: typeof client; throwOnError?: ThrowOnError };

type DataOf<T> = T extends { contentType: string; data: infer TData } ? TData : T;
type SuccessKey<TResponses> = Extract<keyof TResponses, \`2\${string}\`>;
type ErrorKey<TResponses> = Exclude<keyof TResponses, \`2\${string}\`>;
type Success<TResponses> = { status: number; data: DataOf<TResponses[SuccessKey<TResponses>]>; error: undefined; response: Response };
type Failure<TResponses, TInvalid> = {
  status: number;
  data: undefined;
  error: DataOf<TResponses[ErrorKey<TResponses>]> | TInvalid | undefined;
  response: Response;
};

export type RequestResult<TResponses, ThrowOnError extends boolean = true, _THeaders = unknown, TInvalid = never> = ThrowOnError extends true
  ? Success<TResponses>
  : Success<TResponses> | Failure<TResponses, TInvalid>;

type Unwrapped<T, ThrowOnError extends boolean> = ThrowOnError extends true ? (T extends { data: infer TData } ? TData : never) : T;

export type UnwrappedResult<TResponses, ThrowOnError extends boolean = true, THeaders = unknown, TInvalid = never> = Unwrapped<
  RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>,
  ThrowOnError
>;

export type Unwrappable<T extends { data: unknown; error: unknown }> = Promise<T> & {
  unwrap: () => Promise<Extract<T, { error: undefined }>["data"]>;
};

export function withUnwrap<T extends { data: unknown; error: unknown }>(promise: Promise<T>): Unwrappable<T> {
  return Object.assign(promise, {
    unwrap: () =>
      promise.then((result) => {
        if (result.error !== undefined) throw result.error;
        return result.data as Extract<T, { error: undefined }>["data"];
      }),
  });
}

export function unwrapResult<T extends { data: unknown; error: unknown }, ThrowOnError extends boolean>(
  promise: Promise<T>,
  throwOnError: ThrowOnError,
): Promise<Unwrapped<T, ThrowOnError>> {
  return promise.then((result) => (throwOnError ? result.data : result)) as Promise<never>;
}

export function resolveThrowOnError<ThrowOnError extends boolean>(throwOnError: ThrowOnError | undefined, fallback: boolean): ThrowOnError {
  return (throwOnError ?? fallback) as ThrowOnError;
}

export class HttpError<TError = unknown> extends Error {
  status: number;
  data: TError;
  constructor(status: number, data: TError) {
    super(\`Request failed with status \${status}\`);
    this.status = status;
    this.data = data;
  }
}

export class ValidationError extends Error {
  part: string;
  constructor(part: string, issues: ReadonlyArray<{ readonly message: string }>) {
    super(\`The \${part} is invalid: \${issues.map((issue) => issue.message).join("; ")}\`);
    this.part = part;
  }
}

export type ResponseErrorOf<TResponses> = HttpError<DataOf<TResponses[ErrorKey<TResponses>]>>;

export const settings = { baseURL: "" };

function pick(entry: BySchema | undefined, contentType: string): StandardSchema | undefined {
  if (entry === undefined || "~standard" in entry) return entry as StandardSchema | undefined;
  return (entry as Record<string, StandardSchema>)[contentType];
}

async function check(part: string, schema: StandardSchema | undefined, value: unknown): Promise<unknown> {
  if (!schema) return value;
  const result = await schema["~standard"].validate(value);
  if (result.issues) throw new ValidationError(part, result.issues);
  return result.value;
}

async function send(config: RequestConfig) {
  const validators = config.validators ?? {};
  await check("path", validators.path, config.path ?? {});
  await check("query", validators.query, config.query ?? {});
  if (config.body !== undefined) await check("body", pick(validators.body, "application/json"), config.body);
  const path = (config.path ?? {}) as Record<string, unknown>;
  const url = new URL(
    (config.baseURL ?? settings.baseURL) + config.url.replace(/\\{([^}]+)\\}/g, (_, name: string) => encodeURIComponent(String(path[name]))),
  );
  for (const [key, value] of Object.entries((config.query ?? {}) as Record<string, unknown>)) {
    for (const item of [value].flat()) if (item !== undefined) url.searchParams.append(key, String(item));
  }
  const headers = new Headers(config.headers as Record<string, string> | undefined);
  if (config.body !== undefined) headers.set("content-type", "application/json");
  const response = await fetch(url, {
    method: config.method,
    headers,
    body: config.body === undefined ? undefined : JSON.stringify(config.body),
    signal: config.signal ?? null,
  });
  const contentType = response.headers.get("content-type")?.split(";")[0] ?? "";
  const text = await response.text();
  const body = text && contentType === "application/json" ? JSON.parse(text) : text || undefined;
  const data = await check("response", pick(validators.responses?.[String(response.status)], contentType), body);
  if (response.ok) return { status: response.status, data, error: undefined, response };
  if (config.throwOnError ?? true) throw new HttpError(response.status, data);
  return { status: response.status, data: undefined, error: data, response };
}

export function client<TResponses = unknown, ThrowOnError extends boolean = true, THeaders = unknown, TInvalid = never>(
  config: RequestConfig,
): Promise<RequestResult<TResponses, ThrowOnError, THeaders, TInvalid>> {
  return send(config) as Promise<never>;
}
`;

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

const stderr: Record<string, string> = {};

before(() => {
  copyFileSync(petstore, path.join(dir, "petstore.yaml"));
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "client.ts"), customClient);
  for (const [name, plugins] of Object.entries(outputs)) {
    const config = `${name}.config.json`;
    writeFileSync(
      path.join(dir, config),
      JSON.stringify({
        input: "petstore.yaml",
        output: { path: name, extension: { ".ts": ".ts" } },
        plugins: { ts: true, zod: true, reactQuery: pagedHooks, ...plugins },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    stderr[name] = generated.stderr;
    for (const file of tsFiles(path.join(dir, name))) {
      writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    }
  }
});

for (const returnType of ["full", "data", "plain"]) {
  for (const mapped of [false, true]) {
    test(`the client docs/custom-client.md documents compiles and runs with functions and hooks (returnType ${returnType}, mapped types ${mapped})`, async () => {
      assert.notEqual(documentedClient, "");
      const name = `documented-${returnType}-${mapped}`;
      writeFileSync(path.join(dir, `${name}-client.ts`), documentedClient);
      writeFileSync(path.join(dir, `${name}.yaml`), documentedSpec);
      const reactQuery = {
        hooks: true,
        suspense: true,
        returnType: mapped && returnType !== "data" ? "full" : "data",
        infinite: { queryParam: "cursor", initialPageParam: null, nextParam: "next" },
      };
      const swr = { output: { path: "swr" }, returnType: reactQuery.returnType };
      writeFileSync(
        path.join(dir, `${name}.config.json`),
        JSON.stringify({
          input: `${name}.yaml`,
          output: { path: name, extension: { ".ts": ".ts" } },
          adapter: mapped ? { dateType: "date", integerType: "bigint" } : {},
          plugins: { ts: true, zod: true, client: { importPath: `../../${name}-client.ts`, returnType, validator: "zod" }, reactQuery, swr },
        }),
      );
      const generated = spawnSync(process.execPath, [cli, "--config", `${name}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
      assert.equal(generated.status, 0, generated.stderr);
      for (const file of tsFiles(path.join(dir, name))) {
        writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
      }
      typeCheck(`${name}-client.ts`, [name]);
      assert.match(readFileSync(path.join(dir, name, "hooks", "listPets.ts"), "utf8"), /useListPetsSuspenseInfinite/);
      assert.deepEqual(existsSync(path.join(dir, name, ".specmint")) ? readdirSync(path.join(dir, name, ".specmint")) : [], mapped ? ["revivers.ts"] : []);

      const { origin, seen } = await petServer();
      const api = await import(pathToFileURL(path.join(dir, name, "clients", "index.ts")).href);
      const { settings } = await import(pathToFileURL(path.join(dir, `${name}-client.ts`)).href);
      settings.baseURL = `${origin}/api`;
      const result = await api.getPet({ path: { petId: 4 }, query: { fields: ["a", "b"] } });
      const pet = returnType === "data" ? result : result.data;
      if (mapped) {
        assert.equal(pet.id, exactBigints ? 9007199254740993n : 9007199254740992n);
        assert.deepEqual(pet.born, new Date("2024-01-02T03:04:05.000Z"));
      } else {
        assert.equal(pet.born, "2024-01-02T03:04:05.000Z");
      }
      assert.equal(seen[0].url, "/api/pet/4?fields=a%2Cb");
      await assert.rejects(api.getPet({ path: { petId: 2 } }), (error: Error & { status?: number }) => error.status === 404);
      assert.equal((await api.getPet({ path: { petId: 2 }, throwOnError: false })).status, 404);
      const empty = await api.getPet({ path: { petId: 5 }, throwOnError: false });
      assert.deepEqual([empty.data, empty.error], [undefined, { status: 404, statusText: "Not Found" }]);
    });
  }
}

test("suspense and infinite hooks are written for axios and for a client of your own", () => {
  for (const [name, hooks] of Object.entries(hooksFolder)) {
    const file = readFileSync(path.join(dir, name, hooks, "findPetsByStatus.ts"), "utf8");
    assert.match(file, /useFindPetsByStatusSuspense\b/);
    assert.match(file, /useFindPetsByStatusSuspenseInfinite\b/);
  }
});

test("an importPath writes no runtime and the functions and hooks import the module, which the barrel leaves out", () => {
  assert.equal(existsSync(path.join(dir, "custom", ".specmint")), false);
  assert.match(readFileSync(path.join(dir, "custom", "clients", "getPetById.ts"), "utf8"), /from '\.\.\/\.\.\/client\.ts';/);
  assert.doesNotMatch(readFileSync(path.join(dir, "custom", "clients", "index.ts"), "utf8"), /client\.ts';/);
  assert.match(readFileSync(path.join(dir, "custom", "api", "hooks", "getPetById.ts"), "utf8"), /from '\.\.\/\.\.\/\.\.\/client\.ts';/);
  assert.match(readFileSync(path.join(dir, "axios", ".specmint", "transport.ts"), "utf8"), /^import axios from 'axios';$/m);
  assert.doesNotMatch(stderr.axios + stderr.custom, /warn/i);
});

const axiosCallSite = `
import { addPet, createAxiosTransport, getAxiosInstance, getPetById, isValidationError } from "./axios/clients/index.ts";
import type { Pet, PetNotFound } from "./axios/types.ts";
import axios from "axios";

export async function calls(): Promise<void> {
  const found = await getPetById({ path: { petId: 1 }, options: { timeout: 1000, withCredentials: true } });
  if (found.contentType === "application/json") {
    const pet: Pet = found.data;
    const status: 200 = found.status;
    const response: Response = found.response;
    void [pet, status, response];
  }
  const added: Pet = await addPet({ body: { name: "Rex", photoUrls: [] } }).unwrap();
  const lenient = await getPetById({ path: { petId: 2 }, throwOnError: false });
  if (lenient.status === 404) {
    const missing: PetNotFound | { status: number; statusText: string } = lenient.error;
    void missing;
  } else if (isValidationError(lenient.error)) {
    void lenient.error.issues;
  }
  getAxiosInstance().defaults.timeout = 500;
  await getPetById({ path: { petId: 1 }, transport: createAxiosTransport(axios.create()) });
  // @ts-expect-error
  await getPetById({ path: { petId: 1 }, options: { cache: "no-store" } });
  void added;
}
`;

const customCallSite = `
import { useQuery } from "@tanstack/react-query";
import { addPet, getPetById } from "./custom/clients/index.ts";
import { getPetByIdQueryOptions, useAddPet } from "./custom/api/hooks/index.ts";
import type { GetPetByIdResponses, Pet } from "./custom/types.ts";
import { HttpError, settings, ValidationError } from "./client.ts";
import type { ResponseErrorOf } from "./client.ts";

export async function calls(): Promise<void> {
  settings.baseURL = "https://petstore.test";
  const found = await getPetById({ path: { petId: 1 } });
  const pet: Pet | string = found.data;
  const added: Pet = await addPet({ body: { name: "Rex", photoUrls: [] } }).unwrap();
  const lenient = await getPetById({ path: { petId: 2 }, throwOnError: false });
  if (lenient.error instanceof ValidationError) void lenient.error.part;
  // @ts-expect-error
  await getPetById({ path: { petId: "1" } });
  void [pet, added];
}

export function Component(): void {
  const query = useQuery(getPetByIdQueryOptions({ path: { petId: 1 } }));
  const pet: Pet | string | undefined = query.data;
  const error: ResponseErrorOf<GetPetByIdResponses> | Error | null = query.error;
  if (error instanceof HttpError) void error.status;
  useAddPet().mutate({ body: { name: "Rex", photoUrls: [] } });
  void pet;
}
`;

function typeCheck(check: string, roots: string[]): void {
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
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
      ...roots.flatMap((root) => tsFiles(path.join(dir, root))),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

test("the axios client and a call site type-check under tsc --strict, with axios request config as options", () => {
  writeFileSync(path.join(dir, "axios-check.mts"), axiosCallSite);
  typeCheck("axios-check.mts", ["axios"]);
});

test("functions and hooks calling a custom client module type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "custom-check.mts"), customCallSite);
  typeCheck("custom-check.mts", ["custom"]);
});

const customReturnTypesCallSite = `
import { getPetById as body } from "./customData/clients/index.ts";
import { getPetById as plain } from "./customPlain/clients/index.ts";
import type { Pet } from "./customData/types.ts";

export async function calls(): Promise<void> {
  const pet: Pet | string = await body({ path: { petId: 1 } });
  const lenient = await body({ path: { petId: 1 }, throwOnError: false });
  const failure = lenient.error;
  const full: Pet | string = (await plain({ path: { petId: 1 } })).data;
  void [pet, failure, full];
}
`;

test("functions returning the body or the plain promise from a custom client type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "custom-return-types-check.mts"), customReturnTypesCallSite);
  typeCheck("custom-return-types-check.mts", ["customData", "customPlain"]);
});

type Seen = { method: string; url: string; headers: Record<string, string | string[] | undefined>; body: string };

async function petServer(): Promise<{ origin: string; seen: Seen[] }> {
  const seen: Seen[] = [];
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      seen.push({ method: request.method ?? "", url: request.url ?? "", headers: request.headers, body });
      const json = (status: number, value: unknown) => {
        response.writeHead(status, { "content-type": "application/json" });
        response.end(JSON.stringify(value));
      };
      if (request.url === "/api/pet/2") return json(404, { code: 404, message: "no pet 2" });
      if (request.url === "/api/pet/5") {
        response.writeHead(404);
        return response.end();
      }
      if (request.url === "/api/pet/3") return json(200, { id: 3, name: 7, photoUrls: [] });
      if (request.url?.startsWith("/api/pet/4")) {
        response.writeHead(200, { "content-type": "application/json" });
        return response.end('{"id":9007199254740993,"born":"2024-01-02T03:04:05.000Z"}');
      }
      if (request.method === "POST") return json(200, { id: 7, ...JSON.parse(body) });
      if (request.method === "DELETE") {
        response.writeHead(204);
        return response.end();
      }
      if (request.url?.startsWith("/api/pet/findByTags")) return json(200, [{ name: "Rex", photoUrls: [] }]);
      return json(200, { id: 1, name: "Rex", photoUrls: [] });
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  after(() => server.close());
  return { origin: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, seen };
}

test("the axios client sends the path, query, headers and body and returns the parsed and validated response", async () => {
  const { origin, seen } = await petServer();
  const api = await import(pathToFileURL(path.join(dir, "axios", "clients", "index.ts")).href);
  api.client.setConfig({ baseURL: `${origin}/api/` });

  const found = await api.getPetById({ path: { petId: 1 } });
  assert.equal(found.status, 200);
  assert.deepEqual(found.data, { id: 1, name: "Rex", photoUrls: [] });
  assert.equal(found.contentType, "application/json");
  assert.equal(found.headers.get("content-type"), "application/json");
  assert.ok(found.request instanceof Request);
  assert.equal(found.request.url, `${origin}/api/pet/1`);
  assert.ok(found.response instanceof Response);

  const tagged = await api.findPetsByTags({ query: { tags: ["a b", "c/d"], page: "2" } });
  assert.deepEqual(tagged.data, [{ name: "Rex", photoUrls: [] }]);
  await api.getUserByName({ path: { username: "ada/l" }, headers: { "X-Request-Id": "abc" } });
  const added = await api.addPet({ body: { name: "Tom", photoUrls: [] } }).unwrap();
  assert.deepEqual(added, { id: 7, name: "Tom", photoUrls: [] });
  const deleted = await api.deletePet({ path: { petId: 1 } });
  assert.equal(deleted.status, 204);

  const missing = await api.getPetById({ path: { petId: 2 }, throwOnError: false });
  assert.equal(missing.status, 404);
  assert.deepEqual(missing.error, { code: 404, message: "no pet 2" });
  await assert.rejects(api.getPetById({ path: { petId: 2 } }), (error: Error & { status?: number }) => {
    assert.equal(api.isResponseError(error), true);
    assert.equal(error.status, 404);
    assert.match(error.message, /^GET http:\/\/127\.0\.0\.1:\d+\/api\/pet\/2 failed with status 404/);
    return true;
  });

  await assert.rejects(api.getPetById({ path: { petId: 3 } }), (error: Error & { part?: string; status?: number }) => {
    assert.equal(api.isValidationError(error), true);
    assert.equal(error.part, "response");
    assert.equal(error.status, 200);
    return true;
  });
  const before = seen.length;
  await assert.rejects(api.addPet({ body: { name: 1, photoUrls: [] } }), (error: Error & { part?: string }) => error.part === "body");
  assert.equal(seen.length, before);

  const controller = new AbortController();
  controller.abort(new Error("stopped"));
  await assert.rejects(api.getPetById({ path: { petId: 1 }, signal: controller.signal }), /stopped/);

  assert.deepEqual(
    seen.map(({ method, url }) => `${method} ${url}`),
    [
      "GET /api/pet/1",
      "GET /api/pet/findByTags?tags=a%20b&tags=c/d&page=2",
      "GET /api/user/ada%2Fl",
      "POST /api/pet",
      "DELETE /api/pet/1",
      "GET /api/pet/2",
      "GET /api/pet/2",
      "GET /api/pet/3",
    ],
  );
  assert.equal(seen[2].headers["x-request-id"], "abc");
  assert.equal(seen[3].headers["content-type"], "application/json");
  assert.equal(seen[3].body, '{"name":"Tom","photoUrls":[]}');
});

test("the axios transport names a Blob's own type, reports the URL axios sends and aborts with the signal's reason", async () => {
  const { origin, seen } = await petServer();
  const { createAxiosTransport } = await import(pathToFileURL(path.join(dir, "axios", "clients", "index.ts")).href);
  const { default: axios } = await import("axios");

  for (const adapter of ["http", "fetch"]) {
    const transport = createAxiosTransport(axios.create({ baseURL: `${origin}/api`, adapter }));
    const post = (body: unknown, headers: Record<string, string> = {}) => transport({ url: "/pet", method: "POST", headers, body });
    const start = seen.length;
    await post(new Blob(["{}"], { type: "image/png" }));
    await post(new Blob(["{}"], { type: "image/png" }), { "content-type": "image/webp" });
    await post(new Uint8Array(new TextEncoder().encode("x{}x")).subarray(1, 3), { "content-type": "application/octet-stream" });
    await post("{}");
    const form = new FormData();
    form.set("name", "Rex");
    await assert.doesNotReject(transport({ url: "/form", method: "PUT", headers: {}, body: form }));
    const sent = seen.slice(start);
    assert.equal(sent[0].headers["content-type"], "image/png", adapter);
    assert.equal(sent[1].headers["content-type"], "image/webp", adapter);
    assert.equal(sent[2].body, "{}", adapter);
    assert.doesNotMatch(String(sent[3].headers["content-type"]), /urlencoded/, adapter);
    assert.match(String(sent[4].headers["content-type"]), /^multipart\/form-data; ?boundary=/, adapter);
    assert.match(sent[4].body, /name="name"\r\n\r\nRex/, adapter);

    const { request } = await transport({ url: "/pet/1", method: "GET", headers: {}, options: { params: { trace: "on" } } });
    assert.equal(request.url, `${origin}/api/pet/1?trace=on`, adapter);
    assert.equal(seen.at(-1)?.url, "/api/pet/1?trace=on", adapter);

    const reason = new Error("stopped by options");
    const signal = AbortSignal.abort(reason);
    await assert.rejects(transport({ url: "/pet/1", method: "GET", headers: {}, options: { signal } }), (error) => error === reason);
    await assert.rejects(
      transport({ url: "/pet/1", method: "GET", headers: {}, signal: AbortSignal.abort(reason) }),
      (error) => error === reason,
    );
  }
});

test("the axios transport rejects what an interceptor or adapter returns in place of an axios response", async () => {
  const { origin } = await petServer();
  const api = await import(pathToFileURL(path.join(dir, "axios", "clients", "index.ts")).href);
  const { default: axios } = await import("axios");
  const unwrapping = axios.create();
  unwrapping.interceptors.response.use((response) => response.data);
  for (const petId of [1, 2]) {
    for (const throwOnError of [true, false]) {
      await assert.rejects(
        api.getPetById({ path: { petId }, throwOnError, baseURL: `${origin}/api`, transport: api.createAxiosTransport(unwrapping) }),
        /axios resolved GET http:.*\/api\/pet\/\d without an axios response.*response interceptor or adapter/,
      );
    }
  }
  const parsing = axios.create({ adapter: async (config) => ({ data: { id: 1 }, status: 200, statusText: "OK", headers: {}, config }) });
  await assert.rejects(
    api.getPetById({ path: { petId: 1 }, baseURL: origin, transport: api.createAxiosTransport(parsing) }),
    /body that is already parsed.*response interceptor or adapter/,
  );
});

test("a stream body goes through the adapter an instance or call was given, and through fetch only by default", async () => {
  const { origin, seen } = await petServer();
  const { createAxiosTransport } = await import(pathToFileURL(path.join(dir, "axios", "clients", "index.ts")).href);
  const { default: axios } = await import("axios");
  const mocked: unknown[] = [];
  const mock = async (config: { data?: unknown }) => {
    mocked.push(config.data);
    return { data: "", status: 204, statusText: "", headers: {}, config } as never;
  };
  const send = (instance: unknown, options: object = {}) => {
    const body = new Blob(["streamed"]).stream();
    return createAxiosTransport(instance)({ url: `${origin}/api/form`, method: "PUT", headers: {}, body, options });
  };
  await send(axios.create({ adapter: mock }));
  await send(axios.create({ adapter: [mock, "fetch"] }));
  await send(axios.create(), { adapter: mock });
  const later = axios.create();
  later.defaults.adapter = mock;
  await send(later);
  const standard = axios.defaults.adapter;
  axios.defaults.adapter = mock;
  try {
    await send(axios.create());
  } finally {
    axios.defaults.adapter = standard;
  }
  assert.equal(mocked.length, 5);
  assert.ok(mocked.every((data) => data instanceof ReadableStream));
  await assert.rejects(send(axios.create({ adapter: "http" })));
  assert.equal(seen.length, 0);

  await send(axios.create());
  await send(axios.create({ adapter: ["http", "fetch"] }));
  assert.deepEqual(seen.map(({ body }) => body), ["streamed", "streamed"]);
});

test("a custom client module receives each call with its validators and React Query hooks call through it", async () => {
  const { origin, seen } = await petServer();
  const api = await import(pathToFileURL(path.join(dir, "custom", "clients", "index.ts")).href);
  const { settings } = await import(pathToFileURL(path.join(dir, "client.ts")).href);
  settings.baseURL = `${origin}/api`;

  assert.deepEqual((await api.getPetById({ path: { petId: 1 } })).data, { id: 1, name: "Rex", photoUrls: [] });
  assert.deepEqual(await api.addPet({ body: { name: "Tom", photoUrls: [] } }).unwrap(), { id: 7, name: "Tom", photoUrls: [] });
  const missing = await api.getPetById({ path: { petId: 2 }, throwOnError: false });
  assert.deepEqual(missing.error, { code: 404, message: "no pet 2" });
  await assert.rejects(api.getPetById({ path: { petId: 3 } }), (error: Error & { part?: string }) => error.part === "response");
  const before = seen.length;
  await assert.rejects(api.addPet({ body: { name: 1, photoUrls: [] } }), (error: Error & { part?: string }) => error.part === "body");
  await assert.rejects(api.getPetById({ path: { petId: 1.5 } }), (error: Error & { part?: string }) => error.part === "path");
  assert.equal(seen.length, before);
  assert.deepEqual(
    seen.map(({ method, url }) => `${method} ${url}`),
    ["GET /api/pet/1", "POST /api/pet", "GET /api/pet/2", "GET /api/pet/3"],
  );
});

test("React Query hooks call the axios client and a custom client module in a React test", async () => {
  const { origin, seen } = await petServer();
  const axiosApi = await import(pathToFileURL(path.join(dir, "axios", "clients", "index.ts")).href);
  const { settings } = await import(pathToFileURL(path.join(dir, "client.ts")).href);
  axiosApi.client.setConfig({ baseURL: `${origin}/api` });
  axiosApi.getAxiosInstance().defaults.adapter = "http";
  settings.baseURL = `${origin}/api`;
  const nodeFetch = globalThis.fetch;
  GlobalRegistrator.register({ url: "https://app.test/" });
  after(() => GlobalRegistrator.unregister());
  globalThis.fetch = (input: RequestInfo | URL, init?: RequestInit) => nodeFetch(input, { ...init, signal: null });

  const query = await import("@tanstack/react-query");
  const react = await import("react");
  const testing = await import("@testing-library/react");
  for (const name of ["axios", "custom"]) {
    const hooks = await import(pathToFileURL(path.join(dir, name, hooksFolder[name], "index.ts")).href);
    const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: unknown }) => react.createElement(query.QueryClientProvider, { client }, children as never);

    const found = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 1 } }), { wrapper });
    await testing.waitFor(() => assert.equal(found.result.current.isSuccess, true, name));
    assert.deepEqual(found.result.current.data, { id: 1, name: "Rex", photoUrls: [] });

    const invalid = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 3 } }), { wrapper });
    await testing.waitFor(() => assert.equal(invalid.result.current.isError, true, name));
    assert.equal(invalid.result.current.error.part, "response");

    const missing = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 2 } }), { wrapper });
    await testing.waitFor(() => assert.equal(missing.result.current.isError, true, name));
    assert.equal(missing.result.current.error.status, 404);

    const mutation = testing.renderHook(() => hooks.useAddPet(), { wrapper });
    const added = await testing.act(() => mutation.result.current.mutateAsync({ body: { name: "Ada", photoUrls: [] } }));
    assert.deepEqual(added, { id: 7, name: "Ada", photoUrls: [] });
    client.clear();
  }
  assert.deepEqual(
    seen.map(({ method, url }) => `${method} ${url}`),
    [
      "GET /api/pet/1",
      "GET /api/pet/3",
      "GET /api/pet/2",
      "POST /api/pet",
      "GET /api/pet/1",
      "GET /api/pet/3",
      "GET /api/pet/2",
      "POST /api/pet",
    ],
  );
});
