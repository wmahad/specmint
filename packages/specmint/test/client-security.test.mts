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

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-security-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const secureSpec = `
openapi: 3.1.0
info: { title: secure, version: "1" }
servers: [{ url: https://ignored.example.com }]
security: [{ key_header: [] }]
paths:
  /items:
    get:
      operationId: listItems
      responses:
        "200":
          description: ok
          headers: { X-Total: { schema: { type: integer } } }
          content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Item" } } } }
        "401":
          description: no key
          content: { application/json: { schema: { $ref: "#/components/schemas/Unauthorized" } } }
        "404":
          description: none
          content: { application/json: { schema: { $ref: "#/components/schemas/Missing" } } }
  /search:
    get:
      operationId: search
      security: [{ key_query: [] }]
      parameters:
        - { name: q, in: query, schema: { type: string } }
      responses: { "204": { description: none } }
  /session:
    get:
      operationId: getSession
      security: [{ key_cookie: [] }]
      responses: { "204": { description: none } }
  /token:
    get:
      operationId: getToken
      security: [{ bearer: [] }, { basic: [] }]
      responses: { "204": { description: none } }
  /both:
    get:
      operationId: getBoth
      security: [{ key_header: [], key_query: [] }]
      responses: { "204": { description: none } }
  /twice:
    get:
      operationId: getTwice
      security: [{ bearer: [], oauth: [] }]
      responses: { "204": { description: none } }
  /public:
    get:
      operationId: getPublic
      security: []
      responses: { "204": { description: none } }
  /oauth:
    get:
      operationId: getOauth
      security: [{ oauth: [read] }]
      responses: { "204": { description: none } }
  /regional:
    servers:
      - url: "https://{region}.example.com/v2"
        variables: { region: { default: eu } }
    get:
      operationId: getRegional
      security: []
      responses: { "204": { description: none } }
    put:
      operationId: putRegional
      security: []
      servers: [{ url: /v3 }]
      responses: { "204": { description: none } }
components:
  securitySchemes:
    key_header: { type: apiKey, in: header, name: X-API-Key }
    key_query: { type: apiKey, in: query, name: api_key }
    key_cookie: { type: apiKey, in: cookie, name: session }
    bearer: { type: http, scheme: bearer }
    basic: { type: http, scheme: basic }
    oauth:
      type: oauth2
      flows: { clientCredentials: { tokenUrl: https://auth.example.com/token, scopes: { read: r } } }
  schemas:
    Item: { type: object, required: [id], properties: { id: { type: integer } } }
    Unauthorized: { type: object, required: [reason], properties: { reason: { type: string } } }
    Missing: { type: object, required: [missing], properties: { missing: { type: string } } }
`;

const outputs = {
  full: { baseURL: "${process.env.SECURE_API}/api" },
  data: { returnType: "data" },
  plain: { returnType: "plain" },
  lenient: { returnType: "data", throwOnErrorDefault: false },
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

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "secure.yaml"), secureSpec);
  const clients = Object.entries(outputs).flatMap(([name, client]) =>
    transports.map((transport) => [folderOf(name, transport), { transport, ...client }] as const),
  );
  for (const [name, client] of clients) {
    writeFileSync(
      path.join(dir, `${name}.config.json`),
      JSON.stringify({ input: "secure.yaml", output: { path: name, extension: { ".ts": ".ts" } }, plugins: { ts: true, client } }),
    );
    const generated = spawnSync(process.execPath, [cli, "--config", `${name}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    for (const file of tsFiles(path.join(dir, name))) {
      writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    }
  }
});

const callSite = `
import { client, getRegional, isResponseError, listItems } from "./full/clients/index.ts";
import type { EmptyErrorBody } from "./full/clients/index.ts";
import { listItems as dataListItems } from "./data/clients/index.ts";
import { listItems as plainListItems } from "./plain/clients/index.ts";
import { listItems as lenientListItems } from "./lenient/clients/index.ts";
import type { Item, ListItemsResponses, Missing, Unauthorized } from "./full/types.ts";

export async function calls(): Promise<void> {
  client.setConfig({
    auth: (auth) => {
      if (auth.type === "apiKey") return auth.in === "header" ? auth.name : undefined;
      // @ts-expect-error
      return auth.name;
    },
  });

  const full = await listItems();
  const items: Item[] = full.data;
  const status: 200 = full.status;
  const headers: Headers = full.headers;
  type Declared = Parameters<typeof full.headers.get>[0];
  const declared: Extract<Declared, "X-Total"> = "X-Total";
  // @ts-expect-error
  const undeclared: Extract<Declared, "X-Other"> = "X-Other";
  const total: string | null = full.headers.get(declared);
  void [undeclared, total];
  const unwrapped: Item[] = await listItems().unwrap();

  const lenient = await listItems({ throwOnError: false });
  // @ts-expect-error
  const unchecked: Item[] = lenient.data;
  if (lenient.status === 401) {
    const reason: Unauthorized | EmptyErrorBody = lenient.error;
    void reason;
  } else if (lenient.status === 404) {
    const missing: Missing | EmptyErrorBody = lenient.error;
    // @ts-expect-error
    const wrong: Unauthorized | EmptyErrorBody = lenient.error;
    void [missing, wrong];
  } else {
    const ok: Item[] = lenient.data;
    void ok;
  }

  try {
    await listItems();
  } catch (error) {
    if (isResponseError<ListItemsResponses>(error) && error.status === 404) {
      const missing: Missing | EmptyErrorBody = error.data;
      void missing;
    }
  }

  const body: Item[] = await dataListItems();
  // @ts-expect-error
  await dataListItems().unwrap();
  const dataFull = await dataListItems({ throwOnError: false });
  if (dataFull.error === undefined) {
    const ok: Item[] = dataFull.data;
    const dataHeaders: Headers = dataFull.headers;
    const dataDeclared: Extract<Parameters<typeof dataFull.headers.get>[0], "X-Total"> = "X-Total";
    void dataDeclared;
    void [ok, dataHeaders];
  }

  const plain = await plainListItems();
  const plainItems: Item[] = plain.data;
  // @ts-expect-error
  await plainListItems().unwrap();

  const byDefault = await lenientListItems();
  // @ts-expect-error
  const notBody: Item[] = byDefault;
  if (byDefault.error === undefined) {
    const ok: Item[] = byDefault.data;
    void ok;
  }
  const thrown: Item[] = await lenientListItems({ throwOnError: true });

  await getRegional({ baseURL: "https://elsewhere.example.com", auth: "token" });

  void [items, status, headers, unwrapped, unchecked, body, plainItems, notBody, thrown];
}
`;

test("the generated clients and a call site type-check under tsc --strict --noUnusedLocals --noUnusedParameters", () => {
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

type Sent = { method: string; url: string; headers: Record<string, string> };

const sent: Sent[] = [];
let reply: () => Response = () => new Response(null, { status: 204 });

const realFetch = globalThis.fetch;
before(() => {
  process.env.SECURE_API = "https://env.example.com";
  globalThis.fetch = async (input: RequestInfo | URL) => {
    const request = input as Request;
    sent.push({ method: request.method, url: request.url, headers: Object.fromEntries(request.headers) });
    return reply();
  };
});
after(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  sent.length = 0;
  reply = () => new Response(null, { status: 204 });
});

function json(status: number, body: unknown, headers: Record<string, string> = {}): () => Response {
  return () => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
}

async function load(name: keyof typeof outputs, transport: HttpTransport) {
  const api = await import(pathToFileURL(path.join(dir, folderOf(name, transport), "clients", "index.ts")).href);
  if (transport === "axios") api.getAxiosInstance().defaults.adapter = "fetch";
  if (name !== "full") api.client.setConfig({ baseURL: "https://stub.example.com" });
  return api;
}

type Load = (name: keyof typeof outputs) => Promise<any>;

function testBoth(title: string, run: (load: Load, transport: HttpTransport) => Promise<void>): void {
  for (const transport of transports) test(`${title} (${transport})`, () => run((name) => load(name, transport), transport));
}

testBoth("an operation sends the API key or token its security asks for, and none when it needs none", async (load) => {
  const api = await load("full");
  const asked: unknown[] = [];
  api.client.setConfig({
    auth: (auth: { id: string; type: string }) => {
      asked.push(auth);
      return { key_header: "header-key", key_query: "query-key", key_cookie: "cookie-key", basic: "ada:lovelacé", oauth: "oauth-token" }[auth.id];
    },
  });

  await api.listItems();
  await api.search({ query: { q: "x" } });
  await api.getSession();
  await api.getToken();
  await api.getToken({ auth: "bearer-token" });
  await api.getBoth();
  await api.getOauth();
  await api.getPublic();
  await api.listItems({ headers: { "X-API-Key": "explicit" } });

  assert.deepEqual(
    sent.map(({ url }) => url),
    [
      "https://env.example.com/api/items",
      "https://env.example.com/api/search?q=x&api_key=query-key",
      "https://env.example.com/api/session",
      "https://env.example.com/api/token",
      "https://env.example.com/api/token",
      "https://env.example.com/api/both?api_key=query-key",
      "https://env.example.com/api/oauth",
      "https://env.example.com/api/public",
      "https://env.example.com/api/items",
    ],
  );
  assert.equal(sent[0].headers["x-api-key"], "header-key");
  assert.equal(sent[2].headers.cookie, "session=cookie-key");
  assert.equal(sent[3].headers.authorization, `Basic ${Buffer.from("ada:lovelacé").toString("base64")}`);
  assert.equal(sent[4].headers.authorization, "Bearer bearer-token");
  assert.equal(sent[5].headers["x-api-key"], "header-key");
  assert.equal(sent[6].headers.authorization, "Bearer oauth-token");
  assert.deepEqual(Object.keys(sent[7].headers).filter((name) => /auth|key|cookie/.test(name)), []);
  assert.equal(sent[8].headers["x-api-key"], "explicit");
  assert.deepEqual(asked.find((auth) => (auth as { id: string }).id === "oauth"), {
    type: "oauth2",
    id: "oauth",
    scopes: ["read"],
    flows: { clientCredentials: { tokenUrl: "https://auth.example.com/token" } },
  });
  api.client.setConfig({ auth: undefined });
});

testBoth("an operation or path server wins over the configured base URL, and a call's own wins over both", async (load) => {
  const api = await load("full");
  await api.getRegional();
  await api.putRegional();
  await api.getRegional({ baseURL: "https://call.example.com/x/" });
  assert.deepEqual(
    sent.map(({ method, url }) => `${method} ${url}`),
    ["GET https://eu.example.com/v2/regional", "PUT https://env.example.com/v3/regional", "GET https://call.example.com/x/regional"],
  );
});

testBoth("results carry headers, and calls throw or return errors by status as configured", async (load) => {
  const api = await load("full");
  reply = json(200, [{ id: 1 }], { "x-total": "1" });
  const found = await api.listItems();
  assert.deepEqual(found.data, [{ id: 1 }]);
  assert.equal(found.headers.get("x-total"), "1");

  reply = json(404, { missing: "items" });
  const lenient = await api.listItems({ throwOnError: false });
  assert.equal(lenient.status, 404);
  assert.deepEqual(lenient.error, { missing: "items" });
  assert.equal(lenient.headers.get("content-type"), "application/json");
  await assert.rejects(api.listItems(), (error: { status: number; data: unknown }) => {
    assert.equal(api.isResponseError(error), true);
    assert.equal(error.status, 404);
    assert.deepEqual(error.data, { missing: "items" });
    return true;
  });
});

testBoth("returnType data resolves to the body, plain to the full result without unwrap", async (load) => {
  const data = await load("data");
  const plain = await load("plain");
  reply = json(200, [{ id: 2 }]);
  assert.deepEqual(await data.listItems(), [{ id: 2 }]);
  const plainResult = plain.listItems();
  assert.equal(plainResult.unwrap, undefined);
  assert.deepEqual((await plainResult).data, [{ id: 2 }]);

  reply = json(401, { reason: "no key" });
  await assert.rejects(data.listItems(), (error: { status: number }) => error.status === 401);
  const full = await data.listItems({ throwOnError: false });
  assert.equal(full.status, 401);
  assert.deepEqual(full.error, { reason: "no key" });
});

testBoth("throwOnErrorDefault false returns error results unless a call asks to throw", async (load) => {
  const lenient = await load("lenient");
  reply = json(404, { missing: "items" });
  const result = await lenient.listItems();
  assert.equal(result.status, 404);
  assert.deepEqual(result.error, { missing: "items" });
  await assert.rejects(lenient.listItems({ throwOnError: true }), (error: { status: number }) => error.status === 404);
  reply = json(200, [{ id: 3 }]);
  assert.deepEqual(await lenient.listItems({ throwOnError: true }), [{ id: 3 }]);
});

testBoth("schemes of one requirement that share a header send the first one's credential", async (load) => {
  const api = await load("full");
  await api.getTwice({ auth: (auth: { id: string }) => `${auth.id}-token` });
  assert.equal(sent[0].headers.authorization, "Bearer bearer-token");
});

testBoth("an explicit undefined keeps the operation's server and security", async (load) => {
  const api = await load("full");
  await api.getRegional({ baseURL: undefined });
  await api.listItems({ baseURL: undefined, security: undefined, auth: "key" }).catch(() => undefined);
  assert.equal(sent[0].url, "https://eu.example.com/v2/regional");
  assert.equal(sent[1].url, "https://env.example.com/api/items");
  assert.equal(sent[1].headers["x-api-key"], "key");
});

testBoth("a call's relative or empty base URL is sent as it is", async (load, transport) => {
  const api = await load("full");
  const page = "https://page.example.com";
  const urls: string[] = [];
  const RealRequest = globalThis.Request;
  const location = Object.getOwnPropertyDescriptor(globalThis, "location");
  if (transport === "axios") {
    Object.defineProperty(globalThis, "location", { value: { href: `${page}/` }, configurable: true });
    api.getAxiosInstance().defaults.adapter = async (config: { url: string }) => {
      urls.push(config.url);
      return { data: null, status: 204, statusText: "", headers: {}, config };
    };
  } else {
    globalThis.Request = class extends RealRequest {
      constructor(input: string | URL | Request, init?: RequestInit) {
        urls.push(String(input));
        super(new URL(String(input), page), init);
      }
    } as typeof Request;
  }
  try {
    const proxied = await api.getPublic({ baseURL: "/proxy" });
    assert.equal(proxied.request.url, `${page}/proxy/public`);
    await api.getPublic({ baseURL: "" });
    await api.putRegional({ baseURL: "/proxy" });
    await api.putRegional();
  } finally {
    globalThis.Request = RealRequest;
    if (transport === "axios") {
      if (location) Object.defineProperty(globalThis, "location", location);
      else Reflect.deleteProperty(globalThis, "location");
    }
  }
  assert.deepEqual(urls, ["/proxy/public", "/public", "/proxy/regional", "https://env.example.com/v3/regional"]);
});
