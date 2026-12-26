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

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-react-query-")));
after(() => rmSync(dir, { recursive: true, force: true }));

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generate(output: string, hooks: boolean): void {
  const config = `${output}.config.json`;
  writeFileSync(
    path.join(dir, config),
    JSON.stringify({
      input: "petstore.yaml",
      output: { path: output, extension: { ".ts": ".ts" }, defaultBanner: false },
      plugins: { ts: true, client: { baseURL: "https://petstore.test/api" }, reactQuery: { hooks } },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  assert.doesNotMatch(generated.stderr, /reactQuery|warn/i);
}

before(() => {
  copyFileSync(petstore, path.join(dir, "petstore.yaml"));
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  generate("gen", true);
  generate("factories", false);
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

function typeCheck(check: string, root: string): void {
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
      "--skipLibCheck",
      "--pretty", "false",
      "--types", "",
      check,
      ...tsFiles(path.join(dir, root)),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
}

test("generated Petstore factories and hooks type-check against TanStack Query v5 under tsc --strict", () => {
  writeFileSync(path.join(dir, "hooks.mts"), hookCallSite);
  writeFileSync(path.join(dir, "factories.mts"), factoryCallSite);
  typeCheck("hooks.mts", "gen");
  typeCheck("factories.mts", "factories");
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

async function api(): Promise<Api> {
  GlobalRegistrator.register({ url: "https://app.test/" });
  after(() => GlobalRegistrator.unregister());
  const seen: Seen[] = [];
  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const request = new Request(input, init);
    const body = await request.text();
    seen.push({ method: request.method, url: request.url, body });
    if (request.url.endsWith("/pet/2")) {
      return new Response(JSON.stringify({ code: 404, message: "no pet 2" }), { status: 404, headers: { "content-type": "application/json" } });
    }
    const pet = request.method === "POST" ? { id: 7, ...JSON.parse(body) } : { id: 1, name: "Rex", photoUrls: [] };
    return new Response(JSON.stringify(pet), { status: 200, headers: { "content-type": "application/json" } });
  };
  const hooks = await import(pathToFileURL(path.join(dir, "gen", "hooks", "index.ts")).href);
  const query = await import("@tanstack/react-query");
  const react = await import("react");
  const testing = await import("@testing-library/react");
  return { hooks, query, react, testing, seen };
}

test("useQuery, useMutation and the generated hooks fetch through the client in a React test", async () => {
  const { hooks, query, react, testing, seen } = await api();
  const client = new query.QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  const wrapper = ({ children }: { children: unknown }) => react.createElement(query.QueryClientProvider, { client }, children as never);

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
