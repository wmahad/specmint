import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-streaming-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const spec = `
openapi: 3.0.3
info: { title: streaming, version: "1" }
paths:
  /chat:
    post:
      operationId: chat
      tags: [chat]
      requestBody: { required: true, content: { application/json: { schema: { type: object, properties: { prompt: { type: string } } } } } }
      responses:
        "200": { description: ok, content: { text/event-stream: { schema: { $ref: "#/components/schemas/Delta" } } } }
        default: { description: failed, content: { application/json: { schema: { $ref: "#/components/schemas/Problem" } } } }
  /feed:
    get:
      operationId: feed
      tags: [feed]
      responses: { "200": { description: ok, content: { text/event-stream: { schema: { $ref: "#/components/schemas/FeedEvent" } } } } }
  /logs:
    get:
      operationId: logs
      tags: [feed]
      responses: { "200": { description: ok, content: { text/event-stream: { schema: { type: string } } } } }
  /raw:
    get:
      operationId: raw
      tags: [feed]
      responses: { "200": { description: ok, content: { text/event-stream: {} } } }
  /rows:
    get:
      operationId: rows
      tags: [rows]
      responses: { "200": { description: ok, content: { application/x-ndjson: { schema: { type: array, items: { $ref: "#/components/schemas/Row" } } } } } }
  /either:
    get:
      operationId: either
      tags: [rows]
      responses: { "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Row" } }, text/event-stream: { schema: { $ref: "#/components/schemas/Delta" } } } } }
components:
  schemas:
    Delta: { type: object, required: [text], properties: { text: { type: string } } }
    Problem: { type: object, required: [reason], properties: { reason: { type: string } } }
    Row: { type: object, required: [id, at], properties: { id: { type: integer, format: int64 }, at: { type: string, format: date-time } } }
    FeedEvent:
      oneOf:
        - { type: object, required: [event, data], properties: { event: { type: string, enum: [row] }, data: { $ref: "#/components/schemas/Row" } } }
        - { type: object, required: [event, data], properties: { event: { type: string, enum: [note] }, data: { type: string } } }
`;

const outputs: Record<string, { client: object; ts?: object; adapter?: object }> = {
  full: { client: { streaming: true } },
  axios: { client: { streaming: true, transport: "axios" } },
  data: { client: { streaming: true, returnType: "data", validator: "zod" } },
  plain: { client: { streaming: true, returnType: "plain", throwOnErrorDefault: false } },
  dates: { client: { streaming: true, validator: "zod" }, ts: { operations: "inline" }, adapter: { dateType: "date", integerType: "bigint" } },
  sdk: { client: { streaming: true, sdk: { name: "api" } } },
  off: { client: {} },
};

const callSite = `
import { chat, either, feed, logs, raw, rows } from "./full/index.ts";
import type { ChatStreamItem, RowsStreamItem } from "./full/index.ts";
import { chat as chatData, rows as rowsData } from "./data/index.ts";
import { chat as chatPlain } from "./plain/index.ts";
import { rows as rowsDates } from "./dates/index.ts";
import { Api } from "./sdk/index.ts";
import type { Delta, Problem, Row } from "./full/types.ts";

export async function calls(): Promise<void> {
  const result = await chat({ body: { prompt: "hi" }, terminator: "[DONE]" });
  for await (const event of result.stream) {
    const same: ChatStreamItem = event;
    const text: string = event.data.text;
    const id: string | undefined = event.id;
    void [same, text, id, event.event];
  }
  for await (const event of (await feed()).stream) {
    if (event.event === "row") {
      const row: Row = event.data;
      void row;
    } else {
      const note: string = event.data;
      void note;
    }
    void [event.id, event.retry];
  }
  for await (const { data } of (await logs()).stream) void data.toUpperCase();
  for await (const { data } of (await raw()).stream) {
    // @ts-expect-error
    void data.anything;
  }
  for await (const row of (await rows()).stream) {
    const same: RowsStreamItem = row;
    const id: number = row.id;
    void [same, id];
  }
  const lenient = await chat({ body: {}, throwOnError: false });
  if (lenient.error === undefined) {
    for await (const event of lenient.stream) void event.data.text;
  } else {
    const problem: string | undefined = "reason" in lenient.error ? (lenient.error satisfies Problem).reason : undefined;
    const none: undefined = lenient.stream;
    void [problem, none];
  }
  for await (const event of await chatData({ body: {} })) void event.data.text;
  for await (const row of await rowsData()) void row.id;
  const plain = await chatPlain({ body: {} });
  if (plain.stream) for await (const event of plain.stream) void event.data.text;
  for await (const row of (await rowsDates()).stream) {
    const at: Date = row.at;
    const id: bigint = row.id;
    void [at, id];
  }
  for await (const event of (await new Api().chat.chat({ body: {} })).stream) void event.data.text;
  for await (const event of await chat({ body: {} }).unwrap()) void event.data.text;
  const whole: Row | Delta | string = (await either()).data;
  void whole;
  // @ts-expect-error
  await rows({ terminator: "x" });
}
`;

const generated: Record<string, string> = {};

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "spec.yaml"), spec);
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
    const run = spawnSync(process.execPath, [cli, "--config", `${output}.config.json`, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    generated[output] = run.stderr + run.stdout;
  }
});

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

async function load(output: string): Promise<any> {
  return import(pathToFileURL(path.join(dir, output, "index.ts")).href);
}

const encoder = new TextEncoder();

type Mock = { transport: (resolved: { url: string; method: string; signal?: AbortSignal }) => Promise<{ request: Request; response: Response }>; body: ReadableStream<Uint8Array>; cancelled: unknown[] };

function mock(chunks: (string | Uint8Array)[], { type = "text/event-stream", status = 200, open = false } = {}): Mock {
  const cancelled: unknown[] = [];
  const left = [...chunks];
  const body = new ReadableStream<Uint8Array>({
    pull(controller) {
      const chunk = left.shift();
      if (chunk !== undefined) controller.enqueue(typeof chunk === "string" ? encoder.encode(chunk) : chunk);
      else if (!open) controller.close();
      else return new Promise(() => {});
    },
    cancel(reason) {
      cancelled.push(reason);
    },
  });
  return {
    body,
    cancelled,
    transport: async ({ url, method }) => ({
      request: new Request(new URL(url, "https://a.test"), { method }),
      response: new Response(body, { status, headers: { "content-type": type } }),
    }),
  };
}

async function collect(stream: AsyncIterable<any>): Promise<any[]> {
  const items = [];
  for await (const item of stream) items.push(item);
  return items;
}

test("streams of every shape and return type type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "check.mts"), callSite);
  const result = spawnSync(
    tsc,
    [
      "--noEmit", "--strict", "--exactOptionalPropertyTypes", "--noUnusedLocals", "--noUnusedParameters",
      "--module", "nodenext", "--moduleResolution", "nodenext", "--target", "es2023", "--lib", "es2023,dom,dom.asynciterable",
      "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--erasableSyntaxOnly", "--skipLibCheck",
      "--pretty", "false", "--types", "node",
      "check.mts",
      ...Object.keys(outputs).flatMap((output) => tsFiles(path.join(dir, output))),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});

test("the option is off by default, and both settings say what is not streamed", () => {
  assert.match(generated.off ?? "", /chat streams its response as text\/event-stream, .*set plugins\.client\.streaming/);
  assert.match(generated.full ?? "", /either can answer with text\/event-stream or another success content type/);
  assert.ok(!tsFiles(path.join(dir, "off")).some((file) => file.endsWith("streams.ts")));
  assert.ok(!readFileSync(path.join(dir, "full", "clients", "either.ts"), "utf8").includes("toStream"));
});

const events = `\uFEFF: hello\r\nretry: 250\r\nid: 1\r\nevent: delta\r\ndata: {"text":\r\ndata:"héllo 🎉"}\r\n\r\n: ping\r\n\r\ndata: {"text":"b"}\r\nunknown: x\r\n\r\nevent: lost\r\n\r\nid\r\ndata:{"text":"c"}\r\n\r\ndata: {"text":"unfinished"}`;

const parsedEvents = [
  { event: "delta", data: { text: "héllo 🎉" }, id: "1", retry: 250 },
  { event: "message", data: { text: "b" }, id: "1" },
  { event: "message", data: { text: "c" } },
];

for (const [name, text] of Object.entries({ CRLF: events, LF: events.replaceAll("\r\n", "\n"), CR: events.replaceAll("\r\n", "\r") })) {
  test(`events parse the same wherever the chunks split, ${name}`, async () => {
    const { chat } = await load("full");
    const bytes = encoder.encode(text);
    const splits = [1, 2, 3, 7, bytes.length].map((size) => Array.from({ length: Math.ceil(bytes.length / size) }, (_, i) => bytes.slice(i * size, (i + 1) * size)));
    for (let at = 1; at < bytes.length; at++) splits.push([bytes.slice(0, at), new Uint8Array(), bytes.slice(at)]);
    for (const chunks of splits) {
      const { transport, body } = mock(chunks);
      assert.deepEqual(await collect((await chat({ body: {}, transport })).stream), parsedEvents);
      assert.equal(body.locked, false);
    }
  });
}

test("JSON Lines skip blank lines, keep a last line without a newline, and split anywhere", async () => {
  const { rows } = await load("full");
  const bytes = encoder.encode('{"id":1,"at":"é"}\r\n\n{"id":2,"at":"🎉"}\n{"id":3,"at":"c"}');
  for (let at = 1; at < bytes.length; at++) {
    const { transport } = mock([bytes.slice(0, at), bytes.slice(at)], { type: "application/x-ndjson; charset=utf-8" });
    const items = await collect((await rows({ transport })).stream);
    assert.deepEqual(items, [{ id: 1, at: "é" }, { id: 2, at: "🎉" }, { id: 3, at: "c" }]);
  }
});

test("data is read as the spec types it: text, JSON by event name, or whichever fits", async () => {
  const { feed, logs, raw } = await load("full");
  const lines = "data: 12\n\ndata: plain\n\n";
  assert.deepEqual((await collect((await logs({ transport: mock([lines]).transport })).stream)).map((e) => e.data), ["12", "plain"]);
  assert.deepEqual((await collect((await raw({ transport: mock([lines]).transport })).stream)).map((e) => e.data), [12, "plain"]);
  const mixed = 'event: row\ndata: {"id":1,"at":"x"}\n\nevent: note\ndata: 12\n\n';
  assert.deepEqual(await collect((await feed({ transport: mock([mixed]).transport })).stream), [
    { event: "row", data: { id: 1, at: "x" } },
    { event: "note", data: "12" },
  ]);
});

test("the terminator ends the stream, and without it data that is not JSON rejects", async () => {
  const { chat } = await load("full");
  const text = 'data: {"text":"a"}\n\ndata: [DONE]\n\ndata: {"text":"b"}\n\n';
  const ended = mock([text], { open: true });
  assert.deepEqual(await collect((await chat({ body: {}, terminator: "[DONE]", transport: ended.transport })).stream), [{ event: "message", data: { text: "a" } }]);
  assert.equal(ended.cancelled.length, 1);
  await assert.rejects(collect((await chat({ body: {}, transport: mock([text]).transport })).stream), /POST https:\/\/a\.test\/chat streamed data that is not JSON: \[DONE\]/);
});

test("aborting rejects the loop with the reason, cancels the body and releases the reader", async () => {
  const { chat } = await load("full");
  const { transport, body, cancelled } = mock(['data: {"text":"a"}\n\n'], { open: true });
  const controller = new AbortController();
  const reason = new Error("stop");
  const { stream } = await chat({ body: {}, signal: controller.signal, transport });
  const seen: unknown[] = [];
  await assert.rejects(async () => {
    for await (const event of stream) {
      seen.push(event);
      setTimeout(() => controller.abort(reason), 5);
    }
  }, reason);
  assert.equal(seen.length, 1);
  assert.deepEqual(cancelled, [reason]);
  assert.equal(body.locked, false);
});

test("leaving the loop cancels the body and releases the reader", async () => {
  const { chat } = await load("full");
  const { transport, body, cancelled } = mock(['data: {"text":"a"}\n\ndata: {"text":"b"}\n\n'], { open: true });
  for await (const event of (await chat({ body: {}, transport })).stream) {
    assert.equal(event.data.text, "a");
    break;
  }
  assert.equal(cancelled.length, 1);
  assert.equal(body.locked, false);
});

test("an error status rejects, or returns its body without a stream", async () => {
  const { chat, isResponseError } = await load("full");
  const failed = () => mock(['{"reason":"busy"}'], { status: 503, type: "application/json" }).transport;
  await assert.rejects(chat({ body: {}, transport: failed() }), (error: any) => isResponseError(error) && error.data.reason === "busy");
  const result = await chat({ body: {}, throwOnError: false, transport: failed() });
  assert.deepEqual([result.status, result.error, result.data, result.stream], [503, { reason: "busy" }, undefined, undefined]);
  const streamed = mock(["data: no\n\n"], { status: 500 }).transport;
  assert.equal((await chat({ body: {}, throwOnError: false, transport: streamed })).error, "data: no\n\n");
});

test("a success that is not a stream rejects, and an empty one yields nothing", async () => {
  const { chat } = await load("full");
  await assert.rejects(chat({ body: {}, transport: mock(["{}"], { type: "application/json" }).transport }), /answered with application\/json where the spec declares a stream/);
  const empty = async ({ url }: { url: string }) => ({ request: new Request(new URL(url, "https://a.test")), response: new Response(null, { status: 204 }) });
  assert.deepEqual(await collect((await chat({ body: {}, transport: empty })).stream), []);
});

test("each item is validated and revived, and an invalid one ends the loop", async () => {
  const { rows, isValidationError } = await load("dates");
  const type = "application/x-ndjson";
  const good = mock(['{"id":9007199254740993,"at":"2026-01-02T03:04:05Z"}\n'], { type });
  assert.deepEqual(await collect((await rows({ transport: good.transport })).stream), [{ id: 9007199254740993n, at: new Date("2026-01-02T03:04:05Z") }]);
  const { chat, isValidationError: isInvalid } = await load("data");
  const bad = mock(['data: {"text":"a"}\n\ndata: {"text":1}\n\n'], { open: true });
  const seen: string[] = [];
  await assert.rejects(async () => {
    for await (const event of await chat({ body: {}, transport: bad.transport })) seen.push(event.data.text);
  }, (error: any) => isInvalid(error) && error.part === "response");
  assert.deepEqual([seen, bad.cancelled.length], [["a"], 1]);
  assert.equal(typeof isValidationError, "function");
});

test("class methods stream through their instance's client", async () => {
  const { Api } = await load("sdk");
  const api = new Api({ transport: mock(['data: {"text":"a"}\n\n']).transport });
  assert.deepEqual(await collect((await api.chat.chat({ body: {} })).stream), [{ event: "message", data: { text: "a" } }]);
});

for (const output of ["full", "axios"]) {
  test(`events arrive while the server is still sending, and aborting closes the connection (${output})`, async (t) => {
    let live: ServerResponse | undefined;
    const server = createServer((request, response) => {
      if (request.url === "/logs") {
        response.writeHead(500, { "content-type": "application/json" }).end('{"reason":"down"}');
        return;
      }
      live = response;
      response.writeHead(200, { "content-type": "text/event-stream" });
      response.write('data: {"text":"first"}\n\n');
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    t.after(() => {
      server.closeAllConnections();
      server.close();
    });
    const { chat, logs, client } = await load(output);
    client.setConfig({ baseURL: `http://127.0.0.1:${(server.address() as AddressInfo).port}` });
    const controller = new AbortController();
    const { stream } = await chat({ body: { prompt: "hi" }, signal: controller.signal });
    assert.equal((await stream.next()).value.data.text, "first");
    live?.write('data: {"text":"second"}\n\n');
    assert.equal((await stream.next()).value.data.text, "second");
    const closed = new Promise<void>((resolve) => live?.on("close", () => resolve()));
    const pending = stream.next();
    controller.abort();
    await assert.rejects(pending, { name: "AbortError" });
    await closed;
    await assert.rejects(logs(), (error: any) => error.data.reason === "down");
  });
}
