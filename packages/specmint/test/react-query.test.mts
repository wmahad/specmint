import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { GlobalRegistrator } from "@happy-dom/global-registrator";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const petstore = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "petstore.openapi.yaml");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-react-query-")));
after(() => rmSync(dir, { recursive: true, force: true }));

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

const pagesSpec = `
openapi: 3.0.3
info: { title: pages, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: cursor, in: query, schema: { type: string } }
        - { name: limit, in: query, schema: { type: integer } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/PetPage" } } } }
  /tags:
    get:
      operationId: listTags
      parameters: [{ name: page, in: query, schema: { type: integer } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
  /summary:
    get:
      operationId: getSummary
      parameters: [{ name: page, in: query, schema: { type: integer } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { total: { type: integer } } } } } }
components:
  schemas:
    PetPage:
      type: object
      required: [items, meta]
      properties:
        items: { type: array, items: { type: string } }
        meta:
          type: object
          properties:
            next: { type: string, nullable: true }
`;

function generateWith(output: string, input: string, plugins: Record<string, unknown>, adapter: Record<string, unknown> = {}): string {
  const config = `${output}.config.json`;
  writeFileSync(
    path.join(dir, config),
    JSON.stringify({
      input,
      output: { path: output, extension: { ".ts": ".ts" }, defaultBanner: false },
      adapter,
      plugins: { ts: true, client: { baseURL: "https://petstore.test/api" }, ...plugins },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return generated.stderr;
}

function generate(output: string, input: string, reactQuery: Record<string, unknown>, client: Record<string, unknown> = {}): void {
  const stderr = generateWith(output, input, {
    client: { baseURL: "https://petstore.test/api", ...client },
    reactQuery,
  });
  assert.doesNotMatch(stderr, /reactQuery|warn/i);
}

let countedWarnings = "";

before(() => {
  copyFileSync(petstore, path.join(dir, "petstore.yaml"));
  writeFileSync(path.join(dir, "pages.yaml"), pagesSpec);
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  generate("gen", "petstore.yaml", { hooks: true, suspense: {} });
  generate("factories", "petstore.yaml", { hooks: false });
  generate("full", "petstore.yaml", { hooks: true, suspense: true, returnType: "full" });
  generate("paged", "pages.yaml", {
    hooks: true,
    suspense: true,
    infinite: { queryParam: "cursor", initialPageParam: null, nextParam: "meta.next" },
  });
  countedWarnings = generateWith("counted", "pages.yaml", { reactQuery: { hooks: true, infinite: { queryParam: "page" } } });
});

const hookCallSite = `
import { QueryClient, useMutation, useQuery } from "@tanstack/react-query";
import { isResponseError } from "./gen/clients/index.ts";
import {
  addPetMutationKey,
  addPetMutationOptions,
  getInventoryQueryOptions,
  getPetByIdQueryKey,
  getPetByIdQueryOptions,
  useAddPet,
  useDeletePet,
  useGetPetById,
  type GetPetByIdQueryKey,
} from "./gen/hooks/index.ts";
import type { AddPetOptions, AddPetStatus200, GetPetByIdResponses, Pet, PetNotFound } from "./gen/types.ts";
import type { ResponseErrorOf } from "./gen/clients/index.ts";

export function Component(): void {
  const query = useQuery(getPetByIdQueryOptions({ path: { petId: 1 } }));
  const pet: Pet | string | undefined = query.data;
  const error: ResponseErrorOf<GetPetByIdResponses> | Error | null = query.error;
  if (isResponseError<GetPetByIdResponses>(query.error) && query.error.status === 404) {
    const missing: PetNotFound | { status: number; statusText: string } = query.error.data;
    void missing;
  }
  const key: readonly [{ readonly url: "/pet/:petId"; readonly params: { petId: number } }] = getPetByIdQueryKey({ path: { petId: 1 } });
  const inventory: Record<string, number> | undefined = useQuery(getInventoryQueryOptions()).data;

  const mutation = useMutation(addPetMutationOptions());
  mutation.mutate({ body: { name: "Rex", photoUrls: [] } });
  const added: AddPetStatus200 | undefined = mutation.data;
  const mutationKey: readonly [{ readonly url: "/pet" }] = addPetMutationKey();

  const hook = useGetPetById(
    { path: { petId: 1 } },
    { query: { staleTime: 1000, select: (data) => (typeof data === "string" ? data : data.name) }, client: { baseURL: "https://other.test" } },
  );
  const name: string | undefined = hook.data;
  const hookKey: GetPetByIdQueryKey = hook.queryKey;

  const add = useAddPet({
    mutation: {
      client: new QueryClient(),
      onSuccess: (data, variables) => {
        const body: AddPetOptions = variables;
        const result: AddPetStatus200 = data;
        void body;
        void result;
      },
    },
  });
  add.mutate({ body: { name: "Rex", photoUrls: [] } });
  useDeletePet().mutate({ path: { petId: 1 }, headers: { api_key: "k" } });

  const keyed = useGetPetById({ path: { petId: 1 } }, { query: { queryKey: ["tenant", 1] as const } });
  const tenantKey: readonly ["tenant", 1] = keyed.queryKey;
  useAddPet({ mutation: { mutationKey: ["tenant", "addPet"] } });
  void tenantKey;

  // @ts-expect-error
  getPetByIdQueryOptions();
  // @ts-expect-error
  getPetByIdQueryOptions({ path: { petId: "1" } });
  // @ts-expect-error
  useGetPetById();
  // @ts-expect-error
  mutation.mutate({ body: { name: 1, photoUrls: [] } });
  // @ts-expect-error
  add.mutate();

  void [pet, error, key, inventory, added, mutationKey, name, hookKey];
}
`;

const factoryCallSite = `
import { useMutation, useQuery } from "@tanstack/react-query";
import { addPetMutationOptions, getPetByIdQueryOptions } from "./factories/hooks/index.ts";
import type { Pet } from "./factories/types.ts";

export function Component(): void {
  const pet: Pet | string | undefined = useQuery(getPetByIdQueryOptions({ path: { petId: 1 } })).data;
  useMutation(addPetMutationOptions()).mutate({ body: { name: "Rex", photoUrls: [] } });
  void pet;
}
`;

function typeCheck(check: string, ...roots: string[]): void {
  typeCheckWith([], check, ...roots);
}

function typeCheckWith(flags: string[], check: string, ...roots: string[]): void {
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--noUnusedParameters",
      ...flags,
      "--module", "nodenext",
      "--moduleResolution", "nodenext",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--allowImportingTsExtensions",
      "--verbatimModuleSyntax",
      "--skipLibCheck",
      "--pretty", "false",
      "--types", "",
      check,
      ...roots.flatMap((root) => tsFiles(path.join(dir, root))),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

const keyedCallSite = `
import { addPetMutationKey, getPetByIdQueryKey, useGetPetById, type GetPetByIdQueryKey } from "./keyed/hooks/index.ts";
import { useListPetsInfinite } from "./keyed-pages/hooks/index.ts";

export function Component(): void {
  const key: readonly ["app", 2, { readonly operationId: "getPetById"; readonly params: { petId: number } }] = getPetByIdQueryKey({ path: { petId: 1 } });
  const hookKey: GetPetByIdQueryKey = useGetPetById({ path: { petId: 1 } }).queryKey;
  const mutationKey: readonly ["addPet", { readonly url: "/pet" }] = addPetMutationKey();
  const infinite = useListPetsInfinite().queryKey;
  const marked: true = infinite[1].infinite;
  void [key, hookKey, mutationKey, marked];
}
`;

const customCallSite = `
import type { HookOptions } from "./custom/hooks/index.ts";
import type { HookOptions as PagesHookOptions } from "./custom-pages/hooks/index.ts";
import type { AddPetStatus200, Pet } from "./custom/types.ts";

export const options: Partial<HookOptions> = {
  useGetPetById: { staleTime: 1000, enabled: (query) => query.queryKey.length > 0, retry: (count, error) => count < 3 && error instanceof Error },
  useGetPetByIdSuspense: { staleTime: 1000 },
  useAddPet: {
    onSuccess: (data, variables) => {
      const added: AddPetStatus200 = data;
      const body: Pet = variables.body;
      void [added, body];
    },
  },
};

export const pages: Partial<PagesHookOptions> = {
  useListPetsInfinite: { maxPages: 3, staleTime: 1000 },
};

export const wrong: Partial<HookOptions> = {
  // @ts-expect-error
  useGetPetById: { staleTime: "1000" },
  // @ts-expect-error
  useGetPetByIdSuspense: { queryKey: ["pet"] },
  // @ts-expect-error
  useGetInventory: { select: () => 1 },
  // @ts-expect-error
  useAddPet: { mutationKey: ["pet"] },
};

export const unknown: Partial<HookOptions> = {
  // @ts-expect-error
  useNothing: {},
};
`;

const fullCallSite = `
import { QueryClient, useQuery } from "@tanstack/react-query";
import { getPetByIdQueryOptions, useAddPet, useGetPetByIdSuspense, useLoginUser } from "./full/hooks/index.ts";
import type { AddPetStatus200, Pet } from "./full/types.ts";

export function Component(): void {
  const login = useLoginUser({ query: { username: "a", password: "b" } });
  const status: 200 | undefined = login.data?.status;
  const limit: string | null | undefined = login.data?.headers.get("X-Rate-Limit");
  const token: string | undefined = login.data?.data;
  const response: Response | undefined = login.data?.response;

  const pet = useGetPetByIdSuspense({ path: { petId: 1 } });
  const body: Pet | string = pet.data.data;
  const contentType: "application/json" | "application/xml" = pet.data.contentType;

  const selected = useQuery({ ...getPetByIdQueryOptions({ path: { petId: 1 } }), select: (result) => result.status });
  const code: 200 | undefined = selected.data;

  const add = useAddPet({ mutation: { client: new QueryClient() } });
  const added: AddPetStatus200 | undefined = add.data?.data;

  // @ts-expect-error
  const bare: Pet | string | undefined = useLoginUser().data;

  void [status, limit, token, response, body, contentType, code, added, bare];
}
`;

const pagedCallSite = `
import { useInfiniteQuery, useSuspenseInfiniteQuery } from "@tanstack/react-query";
import {
  listPetsInfiniteQueryKey,
  listPetsInfiniteQueryOptions,
  useListPetsInfinite,
  useListPetsSuspense,
  useListPetsSuspenseInfinite,
  type ListPetsInfiniteQueryKey,
} from "./paged/hooks/index.ts";
import { useListTagsInfinite } from "./counted/hooks/index.ts";
import type { PetPage } from "./paged/types.ts";

export function Component(): void {
  const infinite = useListPetsInfinite({ query: { limit: 2 } });
  const pages: PetPage[] | undefined = infinite.data?.pages;
  const cursors: (string | null)[] | undefined = infinite.data?.pageParams;
  void infinite.fetchNextPage();

  const factory = useInfiniteQuery(listPetsInfiniteQueryOptions());
  const factoryPages: PetPage[] | undefined = factory.data?.pages;
  const suspended = useSuspenseInfiniteQuery(listPetsInfiniteQueryOptions({ query: { limit: 1 } }));
  const suspendedPages: PetPage[] = suspended.data.pages;
  const hook = useListPetsSuspenseInfinite({}, { query: { select: (data) => data.pages.flatMap((page) => page.items) } });
  const items: string[] = hook.data;
  const plain: PetPage = useListPetsSuspense().data;

  const key: ListPetsInfiniteQueryKey = listPetsInfiniteQueryKey({ query: { limit: 2 } });
  const marked: true = key[0].infinite;

  const counted = useListTagsInfinite();
  const tags: string[][] | undefined = counted.data?.pages;
  const numbers: number[] | undefined = counted.data?.pageParams;

  // @ts-expect-error
  useListPetsInfinite({ query: { cursor: 1 } });

  void [pages, cursors, factoryPages, suspendedPages, items, plain, marked, tags, numbers];
}
`;

test("generated Petstore factories and hooks type-check against TanStack Query v5 under tsc --strict", () => {
  writeFileSync(path.join(dir, "hooks.mts"), hookCallSite);
  writeFileSync(path.join(dir, "factories.mts"), factoryCallSite);
  typeCheck("hooks.mts", "gen");
  typeCheck("factories.mts", "factories");
});

test("custom keys reach the key types, factories and hooks, and type-check under tsc --strict", async () => {
  generate("keyed", "petstore.yaml", {
    hooks: true,
    suspense: true,
    queryKey: { prefix: ["app", 2], preset: "operationId" },
    mutationKey: { template: ["{operationId}", "{default}"] },
  });
  generate("keyed-pages", "pages.yaml", {
    hooks: true,
    suspense: true,
    infinite: { queryParam: "cursor", initialPageParam: null, nextParam: "meta.next" },
    queryKey: { template: ["app", "{default}", true] },
  });
  writeFileSync(path.join(dir, "keyed.mts"), keyedCallSite);
  typeCheck("keyed.mts", "keyed", "keyed-pages");

  const keyed = await import(pathToFileURL(path.join(dir, "keyed", "hooks", "index.ts")).href);
  const pet = { path: { petId: 1 } };
  const petKey = ["app", 2, { operationId: "getPetById", params: { petId: 1 } }];
  assert.deepEqual(keyed.getPetByIdQueryKey(pet), petKey);
  assert.deepEqual(keyed.getPetByIdSuspenseQueryKey(pet), petKey);
  assert.deepEqual(keyed.getPetByIdQueryOptions(pet).queryKey, petKey);
  assert.deepEqual(keyed.addPetMutationKey(), ["addPet", { url: "/pet" }]);
  assert.deepEqual(keyed.addPetMutationOptions().mutationKey, ["addPet", { url: "/pet" }]);

  generateWith(
    "keyed-bigint",
    "petstore.yaml",
    { reactQuery: { queryKey: { prefix: "app", preset: "operationId" } } },
    { integerType: "bigint" },
  );
  const bigint = await import(pathToFileURL(path.join(dir, "keyed-bigint", "hooks", "index.ts")).href);
  assert.deepEqual(bigint.getPetByIdQueryKey({ path: { petId: 1n } }), ["app", { operationId: "getPetById", params: { petId: "1" } }]);

  const pages = await import(pathToFileURL(path.join(dir, "keyed-pages", "hooks", "index.ts")).href);
  const query = { limit: 2 };
  assert.deepEqual(pages.listPetsQueryKey({ query }), ["app", { url: "/pets" }, query, true]);
  assert.deepEqual(pages.listPetsInfiniteQueryKey({ query }), ["app", { url: "/pets", infinite: true }, query, true]);
});

test("the custom options starter and the hooks that call it type-check under tsc --strict", () => {
  const paging = { infinite: { queryParam: "cursor", initialPageParam: null, nextParam: "meta.next" } };
  const hooks = { hooks: true, suspense: true };
  generate("custom", "petstore.yaml", { ...hooks, customOptions: { importPath: "./useCustomHookOptions" } });
  generate("custom-pages", "pages.yaml", { ...hooks, ...paging, customOptions: { importPath: "../shared/options.ts", name: "useShared" } });
  generateWith("custom-inline", "petstore.yaml", {
    ts: { operations: "inline" },
    client: { returnType: "full" },
    reactQuery: { ...hooks, returnType: "full", customOptions: { importPath: "./useCustomHookOptions" } },
  });
  writeFileSync(path.join(dir, "custom.mts"), customCallSite);
  for (const flags of [[], ["--exactOptionalPropertyTypes"]]) {
    typeCheckWith(flags, "custom.mts", "custom", "custom-pages", "custom-inline");
  }
  assert.match(readFileSync(path.join(dir, "custom-pages", "shared", "options.ts"), "utf8"), /export function useShared</);
});

test("full-result hooks expose status and headers and type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "full.mts"), fullCallSite);
  typeCheck("full.mts", "full");
});

test("infinite and suspense factories and hooks type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "paged.mts"), pagedCallSite);
  typeCheck("paged.mts", "paged", "counted");
});

test("counting pages of a response that is not an array is a warning", () => {
  assert.match(
    countedWarnings,
    /^warning: getSummary: the default infinite page params stop at an empty array, but its response is not an array/m,
  );
  assert.doesNotMatch(countedWarnings, /listTags/);
});

function leavesSpec(): string {
  const text = { type: "string" };
  const operation = (parameter: unknown, leaf: unknown, content = "application/json") => ({
    get: {
      parameters: [{ name: "cursor", in: "query", schema: parameter }],
      responses: {
        "200": { description: "ok", content: { [content]: { schema: { type: "object", properties: { next: leaf, total: { type: "integer" } } } } } },
      },
    },
  });
  const status = { $ref: "#/components/schemas/Status" };
  const paths = {
    optionalString: operation(text, text),
    nullableString: operation(text, { type: "string", nullable: true }),
    nullableRef: operation(text, { allOf: [{ $ref: "#/components/schemas/Cursor" }], nullable: true }),
    optionalInteger: operation({ type: "integer" }, { type: "integer", nullable: true }),
    unionParameter: operation({ oneOf: [text, { type: "integer" }] }, text),
    subsetOfEnum: operation({ type: "string", enum: ["a", "b", "c"] }, { type: "string", enum: ["a", "b"] }),
    namedEnum: operation(status, status),
    literalIntoNamedEnum: operation(status, { type: "string", enum: ["a"] }),
    numericEnum: operation({ type: "integer", enum: [1, 2] }, { type: "integer" }),
    arrayOfStrings: operation({ type: "array", items: text }, { type: "array", items: text }),
    nullableItems: operation({ type: "array", items: text }, { type: "array", items: { type: "string", nullable: true } }),
    objectParameter: operation({ type: "object", properties: { a: text } }, { type: "object", properties: { a: text } }),
    missingField: operation({ type: "object", required: ["a"], properties: { a: text } }, { type: "object", properties: { a: text } }),
    objectLeaf: operation(text, { type: "object", properties: { id: text } }),
    arrayLeaf: operation(text, { type: "array", items: text }),
    unionLeaf: operation(text, { oneOf: [text, { type: "integer" }] }),
    enumParameter: operation({ type: "string", enum: ["a"] }, text),
    textBody: operation(text, text, "text/plain"),
  };
  return JSON.stringify({
    openapi: "3.0.3",
    info: { title: "leaves", version: "1" },
    paths: Object.fromEntries(Object.entries(paths).map(([id, path]) => [`/${id}`, { get: { operationId: id, ...path.get } }])),
    components: { schemas: { Status: { type: "string", enum: ["a", "b"] }, Cursor: text } },
  });
}

test("infinite queries type-check wherever one is written, whatever the page param's type", () => {
  writeFileSync(path.join(dir, "leaves.json"), leavesSpec());
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  const styles = [
    {},
    { enum: { type: "enum" } },
    { enum: { type: "constEnum" } },
    { operations: "inline" },
    { operations: "inline", enum: { type: "enum" } },
    { optionalType: "undefined" },
  ];
  const pagings = [
    { initialPageParam: null, nextParam: "next", previousParam: "next" },
    { initialPageParam: "a", nextParam: "next" },
    { initialPageParam: null, previousParam: "next", getNextPageParam: "() => undefined" },
    { initialPageParam: 1 },
  ];
  const roots: string[] = [];
  for (const [styleIndex, ts] of styles.entries()) {
    for (const [pagingIndex, paging] of pagings.entries()) {
      const root = `leaves-${styleIndex}-${pagingIndex}`;
      generateWith(root, "leaves.json", {
        ts,
        client: { returnType: "full" },
        reactQuery: { hooks: true, suspense: true, returnType: pagingIndex % 2 ? "full" : "data", infinite: { queryParam: "cursor", ...paging } },
      });
      roots.push(root);
    }
  }
  typeCheck("empty.mts", ...roots);
  const written = readdirSync(path.join(dir, "leaves-0-0", "hooks"))
    .filter((file) => readFileSync(path.join(dir, "leaves-0-0", "hooks", file), "utf8").includes("infiniteQueryOptions<"))
    .map((file) => file.replace(/\.ts$/, ""))
    .sort();
  assert.deepEqual(written, [
    "arrayOfStrings",
    "literalIntoNamedEnum",
    "namedEnum",
    "nullableRef",
    "nullableString",
    "objectParameter",
    "optionalInteger",
    "optionalString",
    "subsetOfEnum",
    "unionParameter",
  ]);
  assert.match(readFileSync(path.join(dir, "leaves-1-1", "hooks", "namedEnum.ts"), "utf8"), /initialPageParam: Status\.a,/);
});

const mappedOperations: Record<string, { parameter: object; required?: boolean; body: object }> = (() => {
  const object = (next: object) => ({ type: "object", properties: { next } });
  const strings = { type: "array", items: { type: "string" } };
  const text = { type: "string" };
  const int = { $ref: "#/components/schemas/Int" };
  const level = { $ref: "#/components/schemas/Level" };
  const literals = { type: "integer", enum: [1, 2] };
  const date = { type: "string", format: "date-time" };
  const item = { type: "object", properties: { id: text } };
  return {
    requiredText: { parameter: text, required: true, body: object(text) },
    requiredNullable: { parameter: { type: "string", nullable: true }, required: true, body: object({ type: "string", nullable: true }) },
    described: { parameter: { allOf: [int, { description: "page" }] }, body: strings },
    bounded: { parameter: { allOf: [int, { minimum: 0 }] }, body: object(int) },
    literalsIntoEnum: { parameter: level, body: object(literals) },
    enumIntoLiterals: { parameter: literals, body: object(level) },
    unlisted: { parameter: literals, body: object({ type: "integer", enum: [1, 3] }) },
    nested: { parameter: text, body: { type: "object", properties: { data: { type: "array", items: item } } } },
    root: { parameter: text, body: strings },
    wide: { parameter: { type: "integer", format: "int64" }, body: object({ type: "integer", format: "int64" }) },
    narrow: { parameter: { type: "integer", format: "int64" }, body: object({ type: "integer", format: "int32" }) },
    dated: { parameter: date, body: object(date) },
    labelled: { parameter: date, body: object(text) },
  };
})();

function mappedSpec(): string {
  return JSON.stringify({
    openapi: "3.0.3",
    info: { title: "mapped", version: "1" },
    paths: Object.fromEntries(
      Object.entries(mappedOperations).map(([id, { parameter, required = false, body }]) => [
        `/${id}`,
        {
          get: {
            operationId: id,
            parameters: [{ name: "cursor", in: "query", required, schema: parameter }],
            responses: { "200": { description: "ok", content: { "application/json": { schema: body } } } },
          },
        },
      ]),
    ),
    components: { schemas: { Int: { type: "integer" }, Level: { type: "integer", enum: [1, 2] } } },
  });
}

type MappedPaging = { initialPageParam?: string | null; nextParam?: string };

function skippedProbe(root: string, id: string, paging: MappedPaging, bigint: boolean): string {
  const name = id[0].toUpperCase() + id.slice(1);
  const { initialPageParam: initial = 0, nextParam } = paging;
  const literal = bigint && typeof initial === "number" ? `BigInt(${initial})` : JSON.stringify(initial);
  const lines = [
    `import type { ${name}Options, ${name}Status200 } from "./${root}/types.ts";`,
    `type Query = NonNullable<${name}Options["query"]>;`,
    `type Page = NonNullable<Query["cursor"]>${initial === null ? " | null" : ""};`,
    `declare const lastPage: ${name}Status200 | undefined;`,
    "declare const pageParam: Page;",
    `export const initial: Page = ${literal};`,
  ];
  if (nextParam) {
    const access = nextParam.split(".").map((part) => `?.[${JSON.stringify(part)}]`).join("");
    lines.push(`export const next: Page | null | undefined = lastPage${access};`);
  } else {
    lines.push(`export const next: Page = pageParam + ${bigint ? "BigInt(1)" : "1"};`, "void lastPage;");
  }
  if (initial === null) lines.push('export const first: Query["cursor"] = pageParam;');
  else lines.push("export const sent: Query = { cursor: pageParam };");
  return `${lines.join("\n")}\n`;
}

test("page params of every mapped type are written where they compile and skipped where they would not", () => {
  writeFileSync(path.join(dir, "mapped.json"), mappedSpec());
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  const styles = [{}, { enum: { type: "enum" } }, { enum: { type: "constEnum" } }, { operations: "inline" }, { operations: "inline", enum: { type: "enum" } }];
  const adapters = [
    {},
    { integerType: "bigint", dateType: "date" },
    { unknownType: "any", emptySchemaType: "any", enums: "root" },
  ];
  const pagings: MappedPaging[] = [
    { initialPageParam: null, nextParam: "next" },
    { initialPageParam: "", nextParam: "next" },
    {},
    { nextParam: "next" },
    { initialPageParam: null, nextParam: "data.0.id" },
    { initialPageParam: null, nextParam: "0" },
  ];
  const roots: string[] = [];
  const probes: string[] = [];
  const written = new Map<string, string[]>();
  for (const [styleIndex, ts] of styles.entries()) {
    for (const [adapterIndex, adapter] of adapters.entries()) {
      for (const [pagingIndex, paging] of pagings.entries()) {
        const root = `mapped-${styleIndex}-${adapterIndex}-${pagingIndex}`;
        const stderr = generateWith(root, "mapped.json", { ts, reactQuery: { infinite: { queryParam: "cursor", ...paging } } }, adapter);
        roots.push(root);
        const skipped = [...stderr.matchAll(/writes no infinite query for (\w+):/g)].map((match) => match[1]);
        written.set(root, Object.keys(mappedOperations).filter((id) => !skipped.includes(id)));
        if ("operations" in ts) continue;
        for (const id of skipped) {
          const probe = `probe-${root}-${id}.mts`;
          const bigint = "integerType" in adapter && ["wide", "narrow", "described", "bounded"].includes(id);
          writeFileSync(path.join(dir, probe), skippedProbe(root, id, paging, bigint));
          probes.push(probe);
        }
      }
    }
  }
  typeCheck("empty.mts", ...roots);

  const checked = spawnSync(
    tsc,
    ["--noEmit", "--strict", "--module", "nodenext", "--moduleResolution", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--skipLibCheck", "--types", "", "--pretty", "false", ...probes],
    { cwd: dir, encoding: "utf8" },
  );
  const failing = new Set([...checked.stdout.matchAll(/^(probe-[^(]+)\(/gm)].map((match) => match[1]));
  assert.ok(probes.length > 0);
  assert.deepEqual(probes.filter((probe) => !failing.has(probe)), []);

  const has = (root: string, ...ids: string[]) => {
    for (const id of ids) assert.ok(written.get(root)?.includes(id), `${root} writes no ${id}`);
  };
  has("mapped-0-0-0", "requiredNullable", "literalsIntoEnum", "enumIntoLiterals");
  has("mapped-3-0-0", "literalsIntoEnum", "enumIntoLiterals");
  has("mapped-4-0-0", "enumIntoLiterals");
  has("mapped-0-0-1", "requiredText", "requiredNullable");
  has("mapped-0-0-2", "described", "bounded");
  has("mapped-0-2-2", "described", "bounded");
  has("mapped-0-1-2", "described", "bounded", "wide", "narrow");
  has("mapped-0-1-3", "wide");
  has("mapped-0-1-0", "wide", "dated");
  has("mapped-0-0-4", "nested");
  has("mapped-0-0-5", "root");
});

test("every hook variant type-checks with operation types declared in its file", () => {
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  const roots = ["data", "full"].map((returnType) => {
    const root = `inline-${returnType}`;
    generateWith(root, "petstore.yaml", {
      ts: { operations: "inline" },
      client: { returnType: "full" },
      reactQuery: {
        hooks: true,
        suspense: true,
        returnType,
        infinite: { queryParam: "status", initialPageParam: "available", getNextPageParam: "() => undefined" },
      },
    });
    return root;
  });
  const variants = readFileSync(path.join(dir, "inline-full", "hooks", "findPetsByStatus.ts"), "utf8");
  assert.match(variants, /useFindPetsByStatusSuspenseInfinite/);
  assert.match(variants, /^type FindPetsByStatusOptions = /m);
  typeCheck("empty.mts", ...roots);
});

test("every hook variant type-checks with exactOptionalPropertyTypes", () => {
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  const optional = { in: "query", name: "cursor", schema: { type: "string" } };
  const next = { type: "object", properties: { next: { type: "string" } } };
  const ok = (schema: unknown) => ({ "200": { description: "ok", content: { "application/json": { schema } } } });
  writeFileSync(
    path.join(dir, "exact.json"),
    JSON.stringify({
      openapi: "3.0.3",
      info: { title: "exact", version: "1" },
      paths: {
        "/pets/{id}": {
          get: { operationId: "getPet", parameters: [{ in: "path", name: "id", required: true, schema: { type: "integer" } }], responses: ok(next) },
          delete: { operationId: "deletePet", parameters: [{ in: "path", name: "id", required: true, schema: { type: "integer" } }], responses: { "204": { description: "gone" } } },
        },
        "/pets": { get: { operationId: "listPets", parameters: [optional, { in: "query", name: "limit", schema: { type: "integer" } }], responses: ok(next) } },
        "/toys": { get: { operationId: "listToys", parameters: [optional, { in: "query", name: "kind", required: true, schema: { type: "string" } }], responses: ok(next) } },
        "/owners": { get: { operationId: "listOwners", parameters: [{ ...optional, required: true, schema: { type: "string", nullable: true } }], responses: ok(next) } },
      },
    }),
  );
  const roots: string[] = [];
  for (const optionalType of ["questionToken", "undefined", "questionTokenAndUndefined"]) {
    for (const [returnType, initialPageParam] of [["data", null], ["full", null], ["data", ""]]) {
      const root = `exact-${optionalType}-${returnType}-${initialPageParam === null ? "null" : "text"}`;
      generateWith(root, "exact.json", {
        ts: { optionalType },
        client: { returnType: "full" },
        reactQuery: { hooks: true, suspense: true, returnType, infinite: { queryParam: "cursor", initialPageParam, nextParam: "next" } },
      });
      roots.push(root);
    }
  }
  typeCheckWith(["--exactOptionalPropertyTypes"], "empty.mts", ...roots);
  const paged = readFileSync(path.join(dir, "exact-questionToken-data-null", "hooks", "listToys.ts"), "utf8");
  assert.match(paged, /useListToysSuspenseInfinite/);
});

test("the example config generates hooks without a reactQuery warning, and they type-check", () => {
  const example = readFileSync(path.join(packageDir, "..", "..", "specmint.config.example.mts"), "utf8");
  const local = example
    .replace('"specmint/config"', JSON.stringify(pathToFileURL(path.join(packageDir, "dist", "config.mjs")).href))
    .replace('"https://petstore3.swagger.io/api/v3/openapi.json"', '"../petstore.yaml"')
    .replace(/postGenerate: \[.*\],/, "")
    .replace('format: "auto",', "");
  assert.doesNotMatch(local, /petstore3\.swagger\.io\/api\/v3\/openapi|postGenerate/);
  const project = path.join(dir, "example");
  mkdirSync(project);
  writeFileSync(path.join(project, "specmint.config.mts"), local);
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  assert.doesNotMatch(generated.stderr, /reactQuery|infinite|queryParam/);
  assert.match(readFileSync(path.join(project, "src", "gen", "hooks", "findPetsByTags.ts"), "utf8"), /useFindPetsByTagsSuspenseInfinite/);
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  typeCheck("empty.mts", "example/src/gen/hooks");
});

test("without hooks only the key helpers and factories are written", () => {
  const barrel = readFileSync(path.join(dir, "factories", "hooks", "index.ts"), "utf8");
  assert.match(barrel, /getPetByIdQueryOptions/);
  assert.match(barrel, /addPetMutationOptions/);
  for (const file of tsFiles(path.join(dir, "factories", "hooks"))) {
    assert.doesNotMatch(readFileSync(file, "utf8"), /\buse[A-Z]/, file);
  }
});

type Seen = { method: string; url: string; body: string };

type Api = {
  hooks: any;
  query: typeof import("@tanstack/react-query");
  react: typeof import("react");
  testing: typeof import("@testing-library/react");
  seen: Seen[];
};

let registered = false;
after(async () => {
  if (registered) await GlobalRegistrator.unregister();
});

function respond(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
}

async function api(root = "gen", route?: (request: Request) => Response): Promise<Api> {
  if (!registered) {
    GlobalRegistrator.register({ url: "https://app.test/" });
    registered = true;
  }
  const seen: Seen[] = [];
  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const request = new Request(input, init);
    const body = await request.text();
    seen.push({ method: request.method, url: request.url, body });
    if (route) return route(request);
    if (request.url.endsWith("/pet/2")) {
      return respond({ code: 404, message: "no pet 2" }, 404);
    }
    const pet = request.method === "POST" ? { id: 7, ...JSON.parse(body) } : { id: 1, name: "Rex", photoUrls: [] };
    return respond(pet, 200, { "x-rate-limit": "100" });
  };
  const hooks = await import(pathToFileURL(path.join(dir, root, "hooks", "index.ts")).href);
  const query = await import("@tanstack/react-query");
  const react = await import("react");
  const testing = await import("@testing-library/react");
  return { hooks, query, react, testing, seen };
}

function wrapperFor({ query, react }: Api, client: InstanceType<Api["query"]["QueryClient"]>) {
  return ({ children }: { children: unknown }) => react.createElement(query.QueryClientProvider, { client }, children as never);
}

test("useQuery, useMutation and the generated hooks fetch through the client in a React test", async () => {
  const context = await api();
  const { hooks, query, testing, seen } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  const wrapper = wrapperFor(context, client);

  const factoryQuery = testing.renderHook(() => query.useQuery(hooks.getPetByIdQueryOptions({ path: { petId: 1 } })), { wrapper });
  await testing.waitFor(() => assert.equal(factoryQuery.result.current.isSuccess, true));
  assert.deepEqual(factoryQuery.result.current.data, { id: 1, name: "Rex", photoUrls: [] });
  assert.deepEqual(client.getQueryData([{ url: "/pet/:petId", params: { petId: 1 } }]), { id: 1, name: "Rex", photoUrls: [] });

  const factoryMutation = testing.renderHook(() => query.useMutation<unknown, Error, { body: unknown }>(hooks.addPetMutationOptions()), { wrapper });
  const added = await testing.act(() => factoryMutation.result.current.mutateAsync({ body: { name: "Tom", photoUrls: [] } }));
  assert.deepEqual(added, { id: 7, name: "Tom", photoUrls: [] });

  const hookQuery = testing.renderHook(
    () => hooks.useGetPetById({ path: { petId: 2 } }, { client: { baseURL: "https://other.test/v2" } }),
    { wrapper },
  );
  await testing.waitFor(() => assert.equal(hookQuery.result.current.isError, true));
  assert.equal(hookQuery.result.current.error.status, 404);
  assert.deepEqual(hookQuery.result.current.error.data, { code: 404, message: "no pet 2" });
  assert.deepEqual(hookQuery.result.current.queryKey, [{ url: "/pet/:petId", params: { petId: 2 } }]);

  const selected = testing.renderHook(
    () => hooks.useGetPetById({ path: { petId: 1 } }, { query: { select: (pet: { name: string }) => pet.name } }),
    { wrapper },
  );
  await testing.waitFor(() => assert.equal(selected.result.current.data, "Rex"));

  const keys: unknown[] = [];
  const hookMutation = testing.renderHook(
    () => hooks.useAddPet({ mutation: { onSuccess: (_: unknown, variables: unknown) => keys.push(variables) } }),
    { wrapper },
  );
  await testing.act(() => hookMutation.result.current.mutateAsync({ body: { name: "Ada", photoUrls: [] } }));
  await testing.waitFor(() => assert.deepEqual(hookMutation.result.current.data, { id: 7, name: "Ada", photoUrls: [] }));
  assert.deepEqual(keys, [{ body: { name: "Ada", photoUrls: [] } }]);
  assert.equal(client.getMutationCache().findAll({ mutationKey: hooks.addPetMutationKey() }).length, 2);

  const tenantQuery = testing.renderHook(
    () => hooks.useGetPetById({ path: { petId: 1 } }, { query: { queryKey: ["tenant", 1] } }),
    { wrapper },
  );
  await testing.waitFor(() => assert.equal(tenantQuery.result.current.isSuccess, true));
  assert.deepEqual(tenantQuery.result.current.queryKey, ["tenant", 1]);
  assert.deepEqual(client.getQueryData(["tenant", 1]), { id: 1, name: "Rex", photoUrls: [] });

  const tenantMutation = testing.renderHook(() => hooks.useAddPet({ mutation: { mutationKey: ["tenant", "addPet"] } }), { wrapper });
  await testing.act(() => tenantMutation.result.current.mutateAsync({ body: { name: "Bo", photoUrls: [] } }));
  assert.equal(client.getMutationCache().findAll({ mutationKey: ["tenant", "addPet"] }).length, 1);

  assert.deepEqual(
    seen.map(({ method, url, body }) => `${method} ${url} ${body}`.trim()),
    [
      "GET https://petstore.test/api/pet/1",
      'POST https://petstore.test/api/pet {"name":"Tom","photoUrls":[]}',
      "GET https://other.test/v2/pet/2",
      'POST https://petstore.test/api/pet {"name":"Ada","photoUrls":[]}',
      "GET https://petstore.test/api/pet/1",
      'POST https://petstore.test/api/pet {"name":"Bo","photoUrls":[]}',
    ],
  );
  client.clear();
});

test("hooks take the custom options, and a caller's own options win", async () => {
  const reactQuery = { hooks: true, customOptions: { importPath: "./useCustomHookOptions" } };
  generate("custom-run", "petstore.yaml", reactQuery);
  const starter = path.join(dir, "custom-run", "hooks", "useCustomHookOptions.ts");
  const edited = readFileSync(starter, "utf8").replace(
    "> = {};",
    "> = {\n  useGetPetById: { meta: { from: 'shared' }, gcTime: 1234 },\n  useAddPet: { meta: { from: 'shared' } },\n};",
  );
  assert.match(edited, /gcTime: 1234/);
  writeFileSync(starter, edited);
  generate("custom-run", "petstore.yaml", reactQuery);
  assert.equal(readFileSync(starter, "utf8"), edited);
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  typeCheck("empty.mts", "custom-run");

  const context = await api("custom-run");
  const { hooks, query, testing } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = wrapperFor(context, client);
  const shared = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 1 } }), { wrapper });
  await testing.waitFor(() => assert.equal(shared.result.current.isSuccess, true));
  const own = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 3 } }, { query: { meta: { from: "call" } } }), { wrapper });
  await testing.waitFor(() => assert.equal(own.result.current.isSuccess, true));
  const cached = (petId: number) => client.getQueryCache().find({ queryKey: hooks.getPetByIdQueryKey({ path: { petId } }) });
  assert.deepEqual([cached(1)?.meta, cached(1)?.gcTime], [{ from: "shared" }, 1234]);
  assert.deepEqual([cached(3)?.meta, cached(3)?.gcTime], [{ from: "call" }, 1234]);

  const add = testing.renderHook(() => hooks.useAddPet(), { wrapper });
  await testing.act(() => add.result.current.mutateAsync({ body: { name: "Tom", photoUrls: [] } }));
  assert.deepEqual(client.getMutationCache().find({ mutationKey: hooks.addPetMutationKey() })?.meta, { from: "shared" });
  client.clear();
});

test("a suspense hook suspends until its query resolves inside a Suspense boundary", async () => {
  const context = await api();
  const { hooks, query, react, testing } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  function Pet() {
    const { data, queryKey } = hooks.useGetPetByIdSuspense({ path: { petId: 1 } });
    return react.createElement("p", null, `${data.name} ${JSON.stringify(queryKey)}`);
  }
  const view = testing.render(
    react.createElement(
      query.QueryClientProvider,
      { client },
      react.createElement(react.Suspense, { fallback: react.createElement("p", null, "loading") }, react.createElement(Pet)),
    ),
  );
  assert.ok(view.getByText("loading"));
  assert.ok(await view.findByText('Rex [{"url":"/pet/:petId","params":{"petId":1}}]'));
  view.unmount();
  client.clear();
});

test("an infinite hook pages through a cursor read from the response", async () => {
  const pages: Record<string, { items: string[]; meta: { next: string | null } }> = {
    "": { items: ["a", "b"], meta: { next: "c2" } },
    c2: { items: ["c", "d"], meta: { next: "c3" } },
    c3: { items: ["e"], meta: { next: null } },
  };
  const context = await api("paged", (request) => respond(pages[new URL(request.url).searchParams.get("cursor") ?? ""]));
  const { hooks, query, testing, seen } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = wrapperFor(context, client);

  const paged = testing.renderHook(() => hooks.useListPetsInfinite({ query: { limit: 2 } }), { wrapper });
  await testing.waitFor(() => assert.equal(paged.result.current.isSuccess, true));
  assert.equal(paged.result.current.hasNextPage, true);
  await testing.act(() => paged.result.current.fetchNextPage());
  await testing.act(() => paged.result.current.fetchNextPage());
  await testing.waitFor(() => assert.equal(paged.result.current.data.pages.length, 3));
  assert.equal(paged.result.current.hasNextPage, false);
  assert.deepEqual(
    paged.result.current.data.pages.flatMap((page: { items: string[] }) => page.items),
    ["a", "b", "c", "d", "e"],
  );
  assert.deepEqual(paged.result.current.data.pageParams, [null, "c2", "c3"]);
  assert.deepEqual(paged.result.current.queryKey, [{ url: "/pets", infinite: true }, { limit: 2 }]);
  assert.deepEqual(
    seen.map(({ url }) => url),
    [
      "https://petstore.test/api/pets?limit=2",
      "https://petstore.test/api/pets?limit=2&cursor=c2",
      "https://petstore.test/api/pets?limit=2&cursor=c3",
    ],
  );
  client.clear();
});

test("an infinite hook counts pages until an empty one by default", async () => {
  const tags = [["a", "b"], ["c"], []];
  const context = await api("counted", (request) => respond(tags[Number(new URL(request.url).searchParams.get("page"))] ?? []));
  const { hooks, query, testing, seen } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = wrapperFor(context, client);

  const counted = testing.renderHook(() => hooks.useListTagsInfinite(), { wrapper });
  await testing.waitFor(() => assert.equal(counted.result.current.isSuccess, true));
  assert.deepEqual(counted.result.current.data.pages, [["a", "b"]]);
  assert.equal(counted.result.current.hasNextPage, true);
  await testing.act(() => counted.result.current.fetchNextPage());
  await testing.act(() => counted.result.current.fetchNextPage());
  await testing.waitFor(() => assert.equal(counted.result.current.data.pages.length, 3));
  assert.equal(counted.result.current.hasNextPage, false);
  assert.equal(counted.result.current.hasPreviousPage, false);
  assert.deepEqual(counted.result.current.data.pages, [["a", "b"], ["c"], []]);
  assert.deepEqual(counted.result.current.data.pageParams, [0, 1, 2]);
  assert.deepEqual(
    seen.map(({ url }) => url),
    ["https://petstore.test/api/tags?page=0", "https://petstore.test/api/tags?page=1", "https://petstore.test/api/tags?page=2"],
  );
  client.clear();
});

test("an infinite hook pages with bigint and Date page params", async () => {
  writeFileSync(
    path.join(dir, "clocks.json"),
    JSON.stringify({
      openapi: "3.0.3",
      info: { title: "clocks", version: "1" },
      paths: {
        "/counted": {
          get: {
            operationId: "counted",
            parameters: [
              { name: "cursor", in: "query", schema: { type: "integer", format: "int64" } },
              { name: "limit", in: "query", schema: { type: "integer", format: "int64" } },
            ],
            responses: { "200": { description: "ok", content: { "application/json": { schema: { type: "array", items: { type: "string" } } } } } },
          },
        },
        "/dated": {
          get: {
            operationId: "dated",
            parameters: [{ name: "since", in: "query", schema: { type: "string", format: "date-time" } }],
            responses: {
              "200": {
                description: "ok",
                content: { "application/json": { schema: { type: "object", properties: { until: { type: "string", format: "date-time" } } } } },
              },
            },
          },
        },
      },
    }),
  );
  const mapping = { integerType: "bigint", dateType: "date" };
  generateWith("counting", "clocks.json", { reactQuery: { hooks: true, infinite: { queryParam: "cursor" } } }, mapping);
  generateWith("dating", "clocks.json", { reactQuery: { hooks: true, infinite: { queryParam: "since", initialPageParam: null, nextParam: "until" } } }, mapping);

  const batches = [["a"], ["b"], []];
  const counting = await api("counting", (request) => respond(batches[Number(new URL(request.url).searchParams.get("cursor"))] ?? []));
  const client = new counting.query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const counted = counting.testing.renderHook(() => counting.hooks.useCountedInfinite({ query: { limit: BigInt(1) } }), {
    wrapper: wrapperFor(counting, client),
  });
  await counting.testing.waitFor(() => assert.equal(counted.result.current.isSuccess, true));
  assert.deepEqual(counted.result.current.data.pages, [["a"]]);
  assert.equal(counted.result.current.hasNextPage, true);
  await counting.testing.act(() => counted.result.current.fetchNextPage());
  await counting.testing.act(() => counted.result.current.fetchNextPage());
  await counting.testing.waitFor(() => assert.equal(counted.result.current.data.pages.length, 3));
  assert.equal(counted.result.current.hasNextPage, false);
  assert.deepEqual(counted.result.current.data.pageParams, [BigInt(0), BigInt(1), BigInt(2)]);
  assert.deepEqual(
    counting.seen.map(({ url }) => new URL(url).search),
    ["?limit=1&cursor=0", "?limit=1&cursor=1", "?limit=1&cursor=2"],
  );
  client.clear();

  const until = "2026-01-02T03:04:05.000Z";
  const dating = await api("dating", (request) => respond(new URL(request.url).searchParams.has("since") ? {} : { until }));
  const other = new dating.query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const dated = dating.testing.renderHook(() => dating.hooks.useDatedInfinite(), { wrapper: wrapperFor(dating, other) });
  await dating.testing.waitFor(() => assert.equal(dated.result.current.isSuccess, true));
  assert.deepEqual(dated.result.current.data.pages, [{ until: new Date(until) }]);
  assert.equal(dated.result.current.hasNextPage, true);
  await dating.testing.act(() => dated.result.current.fetchNextPage());
  await dating.testing.waitFor(() => assert.equal(dated.result.current.data.pages.length, 2));
  assert.equal(dated.result.current.hasNextPage, false);
  assert.deepEqual(dated.result.current.data.pageParams, [null, new Date(until)]);
  assert.deepEqual(
    dating.seen.map(({ url }) => new URL(url).searchParams.get("since")),
    [null, until],
  );
  other.clear();
});

test("full-result hooks resolve to the status, headers and body", async () => {
  const context = await api("full");
  const { hooks, query, testing } = context;
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = wrapperFor(context, client);

  const login = testing.renderHook(() => hooks.useLoginUser({ query: { username: "a", password: "b" } }), { wrapper });
  await testing.waitFor(() => assert.equal(login.result.current.isSuccess, true));
  assert.equal(login.result.current.data.status, 200);
  assert.equal(login.result.current.data.headers.get("X-Rate-Limit"), "100");
  assert.ok(login.result.current.data.response instanceof Response);

  const missing = testing.renderHook(() => hooks.useGetPetById({ path: { petId: 2 } }), { wrapper });
  await testing.waitFor(() => assert.equal(missing.result.current.isError, true));
  assert.equal(missing.result.current.error.status, 404);

  const added = testing.renderHook(() => hooks.useAddPet(), { wrapper });
  const result = await testing.act(() => added.result.current.mutateAsync({ body: { name: "Ada", photoUrls: [] } }));
  assert.equal(result.status, 200);
  assert.deepEqual(result.data, { id: 7, name: "Ada", photoUrls: [] });
  client.clear();
});

test("object page params type-check wherever an infinite query is written, for each optionalType", () => {
  writeFileSync(path.join(dir, "empty.mts"), "export {};\n");
  const text = { type: "string" };
  const ref = (name: string) => ({ $ref: `#/components/schemas/${name}` });
  const object = (properties: object, extra: object = {}) => ({ type: "object", properties, ...extra });
  const map = { type: "object", additionalProperties: text };
  const shapes: Record<string, object> = {
    k: object({ k: text }),
    j: object({ j: text }),
    kj: object({ k: text, j: text }),
    requiredK: object({ k: text }, { required: ["k"] }),
    map,
    mapAndK: object({ k: text }, { additionalProperties: text }),
    nested: object({ a: object({ j: text }) }),
    mapOfK: { type: "object", additionalProperties: object({ k: text }) },
    union: { oneOf: [object({ k: text }), object({ j: text })] },
    refs: { allOf: [ref("K"), ref("J")] },
    mapRef: { allOf: [ref("Map"), ref("K")] },
    unionAndObject: { allOf: [ref("Union"), ref("K")] },
    textAndEnum: { allOf: [ref("Text"), ref("Level")] },
  };
  const mapOf = (additionalProperties: object) => ({ type: "object", additionalProperties });
  const onlyNull = { allOf: [object({ j: text }), { allOf: [{ type: "string", nullable: true }, ref("Two")] }], nullable: true };
  const mixedMap = { allOf: [{ oneOf: [{ type: "integer", enum: [1, 2] }, map] }, map], nullable: true };
  const operations = [
    ...Object.entries(shapes).flatMap(([from, parameter]) =>
      Object.entries(shapes).map(([to, next]) => [`${from}Into_${to}`, parameter, next] as const),
    ),
    ["onlyNull", onlyNull, onlyNull] as const,
    ["mapOfKIntoMapField", object({ a: map }), mapOf(object({ k: text }))] as const,
    ["mapOfCatIntoTree", { oneOf: [{ allOf: [ref("Tree"), object({ k: text })] }, mapOf(object({ k: text }))] }, mapOf(ref("Cat"))] as const,
    ["mixedMapIntoK", object({ k: text }), mixedMap] as const,
    ["mapAndOtherKIntoK", object({ k: object({ j: text }) }), { allOf: [ref("Map"), object({ k: { type: "integer" } })] }] as const,
    ["partsIntoWhole", object({ a: { allOf: [ref("K"), ref("J")] } }), object({ a: object({ j: text }) })] as const,
  ];
  writeFileSync(
    path.join(dir, "objects.json"),
    JSON.stringify({
      openapi: "3.0.3",
      info: { title: "objects", version: "1" },
      paths: Object.fromEntries(
        operations.map(([id, parameter, next]) => [
          `/${id}`,
          {
            get: {
              operationId: id,
              parameters: [{ name: "cursor", in: "query", schema: parameter }],
              responses: { "200": { description: "ok", content: { "application/json": { schema: object({ next }) } } } },
            },
          },
        ]),
      ),
      components: {
        schemas: {
          K: object({ k: text }),
          J: object({ j: text }),
          Map: map,
          Two: { type: "integer", enum: [1, 2] },
          Tree: object({ left: ref("Tree"), right: ref("Tree") }),
          Cat: object({ name: text }),
          Union: { nullable: true, oneOf: [text, { type: "integer" }] },
          Text: { type: "string", nullable: true },
          Level: { type: "string", nullable: true, enum: ["a", "b", null] },
        },
      },
    }),
  );
  const roots: string[] = [];
  const written = new Map<string, string[]>();
  for (const optionalType of ["questionToken", "undefined", "questionTokenAndUndefined"]) {
    for (const syntaxType of ["type", "interface"]) {
      const root = `objects-${optionalType}-${syntaxType}`;
      const stderr = generateWith(root, "objects.json", {
        ts: { optionalType, syntaxType },
        reactQuery: { infinite: { queryParam: "cursor", initialPageParam: null, nextParam: "next" } },
      });
      const skipped = new Set([...stderr.matchAll(/writes no infinite query for (\w+):/g)].map((match) => match[1]));
      written.set(root, operations.map(([id]) => id).filter((id) => !skipped.has(id)));
      roots.push(root);
    }
  }
  typeCheckWith(["--exactOptionalPropertyTypes"], "empty.mts", ...roots);
  for (const [root, ids] of written) {
    for (const shape of Object.keys(shapes)) assert.ok(ids.includes(`${shape}Into_${shape}`), `${root} writes no ${shape}Into_${shape}`);
    assert.ok(!ids.includes("kInto_j"), `${root} writes kInto_j`);
    for (const id of ["onlyNull", "mixedMapIntoK", "mapAndOtherKIntoK"]) assert.ok(!ids.includes(id), `${root} writes ${id}`);
    for (const id of ["mapOfKIntoMapField", "mapOfCatIntoTree", "partsIntoWhole"]) {
      assert.equal(ids.includes(id), !root.startsWith("objects-undefined"), `${root} ${id}`);
    }
  }
  assert.ok(written.get("objects-questionToken-type")?.includes("mapInto_k"));
  assert.ok(written.get("objects-questionToken-type")?.includes("kInto_map"));
  assert.ok(!written.get("objects-undefined-type")?.includes("mapInto_k"));
});
