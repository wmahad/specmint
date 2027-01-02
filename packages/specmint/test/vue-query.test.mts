import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { GlobalRegistrator } from "@happy-dom/global-registrator";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const petstore = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "petstore.openapi.yaml");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-vue-query-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const pagesSpec = `
openapi: 3.0.3
info: { title: pages, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: cursor, in: query, schema: { type: string } }
        - { name: tags, in: query, schema: { type: array, items: { type: string } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/PetPage" } } } }
  /pets/search:
    post:
      operationId: searchPets
      parameters: [{ name: page, in: query, schema: { type: integer, format: int64 } }]
      requestBody: { required: true, content: { application/json: { schema: { type: object, properties: { name: { type: string } } } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
  /owners/{id}:
    get:
      operationId: getOwner
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer, format: int64 } }
        - { name: X-Tenant, in: header, schema: { type: string } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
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

const cursorPaging = { queryParam: "cursor", initialPageParam: null, nextParam: "meta.next" };

function run(output: string, input: string, plugins: Record<string, unknown>, adapter: Record<string, unknown> = {}) {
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
  return spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
}

function generate(output: string, input: string, plugins: Record<string, unknown>, adapter: Record<string, unknown> = {}): void {
  const generated = run(output, input, plugins, adapter);
  assert.equal(generated.status, 0, generated.stderr);
  assert.doesNotMatch(generated.stderr, /warn/i);
}

function typeCheck(files: string[], roots: string[], flags: string[] = []): void {
  const generated = roots.flatMap((root) =>
    readdirSync(path.join(dir, root), { recursive: true, encoding: "utf8" })
      .filter((file) => file.endsWith(".ts"))
      .map((file) => path.join(dir, root, file)),
  );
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
      ...files,
      ...generated,
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

before(() => {
  copyFileSync(petstore, path.join(dir, "petstore.yaml"));
  writeFileSync(path.join(dir, "pages.yaml"), pagesSpec);
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  generate("gen", "petstore.yaml", { vueQuery: { hooks: true } });
  generate("paged", "pages.yaml", { vueQuery: { hooks: true, query: { methods: ["GET", "POST"] }, infinite: cursorPaging } });
});

const callSite = `
import { computed, reactive, ref } from "vue";
import { QueryClient, useMutation, useQuery } from "@tanstack/vue-query";
import {
  addPetMutationKey,
  addPetMutationOptions,
  getInventoryQueryOptions,
  getPetByIdQueryKey,
  getPetByIdQueryOptions,
  useAddPet,
  useDeletePet,
  useFindPetsByTags,
  useGetPetById,
  type GetPetByIdQueryKey,
} from "./gen/hooks/index.ts";
import { listPetsInfiniteQueryOptions, useListPetsInfinite } from "./paged/hooks/index.ts";
import type { AddPetOptions, AddPetStatus200, GetPetByIdResponses, Pet } from "./gen/types.ts";
import type { PetPage } from "./paged/types.ts";
import type { ResponseErrorOf } from "./gen/clients/index.ts";

export async function setup(): Promise<void> {
  const client = new QueryClient();
  const id = ref(1);
  const path = ref({ petId: 1 });

  const query = useQuery(getPetByIdQueryOptions({ path: { petId: 1 } }));
  const pet: Pet | string | undefined = query.data.value;
  const error: ResponseErrorOf<GetPetByIdResponses> | Error | null = query.error.value;
  const inventory: Record<string, number> | undefined = useQuery(getInventoryQueryOptions()).data.value;
  useQuery({ ...getPetByIdQueryOptions({ path: () => ({ petId: id.value }) }), staleTime: 1000 });
  const fetched: Pet | string = await client.fetchQuery(getPetByIdQueryOptions({ path }));
  const cached: Pet | string | undefined = client.getQueryData(getPetByIdQueryOptions({ path }).queryKey);
  const key: readonly [{ readonly url: "/pet/:petId"; readonly params: { petId: number } }] = getPetByIdQueryKey({ path: { petId: 1 } });

  useGetPetById({ path });
  useGetPetById(ref({ path: { petId: 1 } }));
  useGetPetById(reactive({ path: { petId: 1 } }));
  useGetPetById(() => ({ path: { petId: id.value } }));
  useGetPetById(computed(() => ({ path: { petId: id.value } })));
  useFindPetsByTags({ query: computed(() => (id.value > 1 ? { tags: ["dog"] } : undefined)) });

  const hook = useGetPetById(
    { path: () => ({ petId: id.value }) },
    { query: { enabled: () => id.value > 0, staleTime: id, select: (data) => (typeof data === "string" ? data : data.name) }, client: { baseURL: "https://other.test" } },
  );
  const name: string | undefined = hook.data.value;
  const hookKey: GetPetByIdQueryKey = hook.queryKey.value;
  await hook.suspense();
  const tenantKey: readonly ["tenant", 1] = useGetPetById({ path }, { query: { queryKey: ["tenant", 1] as const } }).queryKey.value;
  const getterKey: (string | number)[] = useGetPetById({ path }, { query: { queryKey: () => ["tenant", id.value] } }).queryKey.value;

  const mutation = useMutation(addPetMutationOptions());
  mutation.mutate({ body: { name: "Rex", photoUrls: [] } });
  const added: AddPetStatus200 | undefined = mutation.data.value;
  const mutationKey: readonly [{ readonly url: "/pet" }] = addPetMutationKey();
  const add = useAddPet({
    mutation: {
      client,
      retry: ref(2),
      onSuccess: (data, variables) => {
        const result: AddPetStatus200 = data;
        const body: AddPetOptions = variables;
        void [result, body];
      },
    },
  });
  await add.mutateAsync({ body: { name: "Rex", photoUrls: [] } });
  useDeletePet().mutate({ path: { petId: 1 }, headers: { api_key: "k" } });

  const infinite = useListPetsInfinite({ query: () => ({ tags: ["a"] }) });
  const pages: PetPage[] | undefined = infinite.data.value?.pages;
  const cursors: (string | null)[] | undefined = infinite.data.value?.pageParams;
  const marked: true = infinite.queryKey.value[0].infinite;
  const items: string[] | undefined = useListPetsInfinite({}, { query: { select: (data) => data.pages.flatMap((page) => page.items) } }).data.value;
  await client.prefetchInfiniteQuery(listPetsInfiniteQueryOptions());

  // @ts-expect-error
  useGetPetById();
  // @ts-expect-error
  useGetPetById({ path: { petId: "1" } });
  // @ts-expect-error
  useGetPetById({ path: ref({ petId: "1" }) });
  // @ts-expect-error
  useGetPetById({ path: { petId: id } });
  // @ts-expect-error
  useGetPetById({ path }, { query: { queryFn: () => undefined } });
  // @ts-expect-error
  getPetByIdQueryKey({ path });
  // @ts-expect-error
  add.mutate();
  // @ts-expect-error
  useListPetsInfinite({ query: { cursor: 1 } });

  void [pet, error, inventory, fetched, cached, key, name, hookKey, tenantKey, getterKey, added, mutationKey, pages, cursors, marked, items];
}
`;

const customCallSite = `
import type { HookOptions } from "./custom/hooks/index.ts";

export const options: Partial<HookOptions> = {
  useListPets: { staleTime: 1000, enabled: (query) => query.queryKey.length > 0 },
  useListPetsInfinite: { maxPages: 3 },
  useSearchPets: { onSuccess: (data, variables) => void [data.length, variables.body] },
};

export const wrong: Partial<HookOptions> = {
  // @ts-expect-error
  useListPets: { staleTime: "1000" },
  // @ts-expect-error
  useListPetsInfinite: { queryKey: ["pets"] },
  // @ts-expect-error
  useSearchPets: { mutationKey: ["pets"] },
};
`;

test("generated factories and hooks type-check against Vue Query v5 under tsc --strict", () => {
  const customOptions = { importPath: "./useCustomHookOptions" };
  generate("factories", "petstore.yaml", { vueQuery: true });
  generate("custom", "pages.yaml", { vueQuery: { hooks: true, infinite: cursorPaging, customOptions } });
  generate("full", "pages.yaml", { vueQuery: { hooks: true, infinite: cursorPaging, returnType: "full" } });
  generate(
    "inline",
    "pages.yaml",
    { ts: { operations: "inline" }, vueQuery: { hooks: true, query: { methods: ["GET", "POST"] }, infinite: { queryParam: "page" }, customOptions } },
    { integerType: "bigint" },
  );
  writeFileSync(path.join(dir, "call.mts"), callSite);
  writeFileSync(path.join(dir, "custom.mts"), customCallSite);
  const roots = ["gen", "paged", "factories", "custom", "full", "inline"];
  typeCheck(["call.mts", "custom.mts"], roots);
  typeCheck(["custom.mts"], roots, ["--exactOptionalPropertyTypes"]);
});

test("reactQuery and vueQuery write side by side, and one folder for both is an error", () => {
  generate("both", "petstore.yaml", { reactQuery: { hooks: true }, vueQuery: { output: { path: "vue-hooks" }, hooks: true } });
  assert.match(readFileSync(path.join(dir, "both", "hooks", "getPetById.ts"), "utf8"), /@tanstack\/react-query/);
  assert.match(readFileSync(path.join(dir, "both", "vue-hooks", "getPetById.ts"), "utf8"), /@tanstack\/vue-query/);
  typeCheck([], ["both"]);

  const shared = run("shared", "petstore.yaml", { reactQuery: true, vueQuery: true });
  assert.notEqual(shared.status, 0);
  assert.match(shared.stderr, /reactQuery writes hooks\/index\.ts, which the vueQuery barrel also writes; give reactQuery another output\.path/);
});

const treeSpec = `
openapi: 3.0.3
info: { title: tree, version: "1" }
paths:
  /tree:
    get:
      operationId: getTree
      responses: { "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } } }
components:
  schemas:
    Tree: { oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/Tree" } }] }
`;

const treeCallSite = `
import { useQuery } from "@tanstack/vue-query";
import type { Tree } from "./tree/types.ts";
import { getTreeQueryOptions, useGetTree } from "./tree/hooks/index.ts";

type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;

const tree = useGetTree();
const length = useGetTree({}, { query: { select: (value) => value.length } });
const plain = useQuery(getTreeQueryOptions());

export const same: [
  Same<typeof tree.data.value, Tree | undefined>,
  Same<typeof length.data.value, number | undefined>,
  Same<typeof plain.data.value, Tree | undefined>,
] = [true, true, true];
`;

test("a response that is an array of itself keeps its type, and warns when the hook files are type-checked", () => {
  writeFileSync(path.join(dir, "tree.yaml"), treeSpec);
  generate("tree", "tree.yaml", { vueQuery: { hooks: true, output: { path: "hooks", banner: "// @ts-nocheck" } } });
  writeFileSync(path.join(dir, "tree.mts"), treeCallSite);
  typeCheck(["tree.mts"], ["tree"]);

  const checked = run("tree-checked", "tree.yaml", { vueQuery: true });
  assert.equal(checked.status, 0, checked.stderr);
  assert.match(checked.stderr, /getTree takes or returns a type that contains itself .*set plugins\.vueQuery\.output\.banner to `\/\/ @ts-nocheck`/);
});

type Seen = { method: string; url: string; body: string };

type Api = {
  hooks: any;
  query: typeof import("@tanstack/vue-query");
  vue: typeof import("vue");
  seen: Seen[];
};

let registered = false;
after(async () => {
  if (registered) await GlobalRegistrator.unregister();
});

async function api(root: string, route: (request: Request) => unknown): Promise<Api> {
  if (!registered) {
    GlobalRegistrator.register({ url: "https://app.test/" });
    registered = true;
  }
  const seen: Seen[] = [];
  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const request = new Request(input, init);
    seen.push({ method: request.method, url: request.url, body: await request.clone().text() });
    return new Response(JSON.stringify(await route(request)), { status: 200, headers: { "content-type": "application/json" } });
  };
  const hooks = await import(pathToFileURL(path.join(dir, root, "hooks", "index.ts")).href);
  return { hooks, query: await import("@tanstack/vue-query"), vue: await import("vue"), seen };
}

function petOf(request: Request): unknown {
  const id = Number(new URL(request.url).pathname.split("/").at(-1));
  return { id, name: `pet ${id}`, photoUrls: [] };
}

function mount<T>({ query, vue }: Api, setup: () => T, text: (state: T) => unknown = () => "") {
  const queryClient = new query.QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  let state!: T;
  const app = vue.createApp(
    vue.defineComponent({
      setup() {
        state = setup();
        return () => vue.h("p", String(text(state)));
      },
    }),
  );
  app.use(query.VueQueryPlugin, { queryClient });
  const root = document.createElement("div");
  app.mount(root);
  return {
    state,
    root,
    queryClient,
    unmount() {
      app.unmount();
      queryClient.clear();
    },
  };
}

async function waitFor(check: () => void): Promise<void> {
  const deadline = Date.now() + 5000;
  while (true) {
    try {
      check();
      return;
    } catch (error) {
      if (Date.now() > deadline) throw error;
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
  }
}

test("a component refetches when its parameters change, whichever part of them is reactive", async () => {
  const context = await api("gen", petOf);
  const { hooks, query, vue, seen } = context;
  const forms: Record<string, (petId: { value: number }) => unknown> = {
    "a getter for a group": (petId) => ({ path: () => ({ petId: petId.value }) }),
    "a computed for a group": (petId) => ({ path: vue.computed(() => ({ petId: petId.value })) }),
    "a getter for all options": (petId) => () => ({ path: { petId: petId.value } }),
    "a computed for all options": (petId) => vue.computed(() => ({ path: { petId: petId.value } })),
  };
  for (const [form, options] of Object.entries(forms)) {
    for (const use of ["hook", "factory"]) {
      seen.length = 0;
      const petId = vue.ref(1);
      const view = mount(
        context,
        () => (use === "hook" ? hooks.useGetPetById(options(petId)) : query.useQuery(hooks.getPetByIdQueryOptions(options(petId)))),
        (pet: any) => pet.data.value?.name,
      );
      await waitFor(() => assert.equal(view.root.textContent, "pet 1", `${form} through the ${use}`));
      petId.value = 2;
      await waitFor(() => assert.equal(view.root.textContent, "pet 2", `${form} through the ${use}`));
      assert.deepEqual(seen.map(({ url }) => url), ["https://petstore.test/api/pet/1", "https://petstore.test/api/pet/2"]);
      assert.deepEqual(view.queryClient.getQueryData(hooks.getPetByIdQueryKey({ path: { petId: 2 } })), { id: 2, name: "pet 2", photoUrls: [] });
      if (use === "hook") assert.deepEqual((view.state as any).queryKey.value, hooks.getPetByIdQueryKey({ path: { petId: 2 } }));
      view.unmount();
    }
  }
});

test("a change inside a ref refetches, and the old entry keeps its own parameters", async () => {
  const context = await api("gen", petOf);
  const { hooks, vue } = context;
  const path = vue.ref({ petId: 1 });
  const view = mount(context, () => hooks.useGetPetById({ path }), (pet: any) => pet.data.value?.name);
  await waitFor(() => assert.equal(view.root.textContent, "pet 1"));
  path.value.petId = 2;
  await waitFor(() => assert.equal(view.root.textContent, "pet 2"));
  await view.queryClient.refetchQueries({ type: "all" });
  for (const petId of [1, 2]) {
    assert.deepEqual(view.queryClient.getQueryData(hooks.getPetByIdQueryKey({ path: { petId } })), { id: petId, name: `pet ${petId}`, photoUrls: [] });
  }
  view.unmount();
});

test("a reactive parameter group that is empty has the key of a call without it", async () => {
  const context = await api("paged", () => ({ items: [], meta: {} }));
  const { hooks, vue, seen } = context;
  const tags = vue.ref<string[]>([]);
  const view = mount(context, () => hooks.useListPets({ query: () => (tags.value.length > 0 ? { tags: tags.value } : undefined) }));
  assert.deepEqual((view.state as any).queryKey.value, hooks.listPetsQueryKey());
  await waitFor(() => assert.equal(seen.length, 1));
  tags.value.push("dog");
  assert.deepEqual((view.state as any).queryKey.value, hooks.listPetsQueryKey({ query: { tags: ["dog"] } }));
  await waitFor(() => assert.deepEqual(seen.map(({ url }) => url), ["https://petstore.test/api/pets", "https://petstore.test/api/pets?tags=dog"]));
  view.unmount();
});

test("a body, a header and a caller's own key may be reactive", async () => {
  const context = await api("paged", (request) => request.headers.get("x-tenant") ?? "none");
  const { hooks, vue, seen } = context;
  const name = vue.ref("Rex");
  const tenant = vue.ref("a");
  const view = mount(context, () => ({
    search: hooks.useSearchPets({ body: () => ({ name: name.value }) }),
    owner: hooks.useGetOwner(
      { path: { id: 1 }, headers: () => ({ "X-Tenant": tenant.value }) },
      { query: { queryKey: () => ["owner", tenant.value] }, client: { baseURL: "https://other.test" } },
    ),
  }));
  await waitFor(() => assert.equal(view.state.owner.data.value, "a"));
  name.value = "Tom";
  tenant.value = "b";
  await waitFor(() => assert.equal(view.state.owner.data.value, "b"));
  assert.deepEqual(view.state.owner.queryKey.value, ["owner", "b"]);
  assert.equal(view.queryClient.getQueryData(["owner", "a"]), "a");
  await waitFor(() =>
    assert.deepEqual(
      seen.filter(({ method }) => method === "POST").map(({ body }) => body),
      ['{"name":"Rex"}', '{"name":"Tom"}'],
    ),
  );
  assert.ok(seen.some(({ url }) => url === "https://other.test/owners/1"));
  view.unmount();
});

test("a mutation hook sends its variables through the client", async () => {
  const context = await api("gen", async (request) => ({ id: 7, ...(await request.json()) }));
  const { hooks } = context;
  const saved: unknown[] = [];
  const view = mount(context, () => hooks.useAddPet({ mutation: { onSuccess: (_: unknown, variables: unknown) => saved.push(variables) } }));
  const add = view.state as any;
  await add.mutateAsync({ body: { name: "Ada", photoUrls: [] } });
  await waitFor(() => assert.deepEqual(add.data.value, { id: 7, name: "Ada", photoUrls: [] }));
  assert.deepEqual(saved, [{ body: { name: "Ada", photoUrls: [] } }]);
  assert.equal(view.queryClient.getMutationCache().findAll({ mutationKey: hooks.addPetMutationKey() }).length, 1);
  view.unmount();
});

test("an infinite hook pages through a cursor and starts again when its parameters change", async () => {
  const context = await api("paged", (request) => {
    const params = new URL(request.url).searchParams;
    const tag = params.get("tags");
    return params.get("cursor") === null ? { items: [`${tag} 1`], meta: { next: "c2" } } : { items: [`${tag} 2`], meta: { next: null } };
  });
  const { hooks, vue } = context;
  const tag = vue.ref("dog");
  const view = mount(context, () => hooks.useListPetsInfinite({ query: () => ({ tags: [tag.value] }) }));
  const pets = view.state as any;
  const items = () => pets.data.value?.pages.flatMap((page: { items: string[] }) => page.items);
  await waitFor(() => assert.deepEqual(items(), ["dog 1"]));
  await pets.fetchNextPage();
  await waitFor(() => assert.deepEqual(items(), ["dog 1", "dog 2"]));
  assert.equal(pets.hasNextPage.value, false);
  tag.value = "cat";
  await waitFor(() => assert.deepEqual(items(), ["cat 1"]));
  assert.deepEqual(pets.queryKey.value, [{ url: "/pets", infinite: true }, { tags: ["cat"] }]);
  view.unmount();
});

test("a bigint parameter is text in the key, and a caller's options win over the custom ones", async () => {
  const vueQuery = { hooks: true, customOptions: { importPath: "./useCustomHookOptions" } };
  generate("custom-run", "pages.yaml", { vueQuery }, { integerType: "bigint" });
  const starter = path.join(dir, "custom-run", "hooks", "useCustomHookOptions.ts");
  const edited = readFileSync(starter, "utf8").replace("> = {};", "> = {\n  useGetOwner: { meta: { from: 'shared' }, gcTime: 1234 },\n};");
  assert.match(edited, /gcTime: 1234/);
  writeFileSync(starter, edited);

  const context = await api("custom-run", () => "Ada");
  const { hooks, vue, seen } = context;
  const id = vue.ref(1n);
  const view = mount(context, () => hooks.useGetOwner({ path: () => ({ id: id.value }) }, { query: { meta: { from: "call" } } }));
  await waitFor(() => assert.equal((view.state as any).data.value, "Ada"));
  id.value = 2n ** 60n;
  await waitFor(() => assert.equal(seen.at(-1)?.url, "https://petstore.test/api/owners/1152921504606846976"));
  const cached = view.queryClient.getQueryCache().find({ queryKey: [{ url: "/owners/:id", params: { id: "1152921504606846976" } }] });
  assert.deepEqual([cached?.meta, cached?.gcTime], [{ from: "call" }, 1234]);
  view.unmount();
});
