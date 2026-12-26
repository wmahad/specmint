import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-client-bodies-")));
after(() => rmSync(dir, { recursive: true, force: true }));

const bodiesSpec = `
openapi: 3.0.3
info: { title: bodies, version: "1" }
paths:
  /things:
    post:
      operationId: createThing
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses:
        "201":
          description: made
          content: { application/json: { schema: { $ref: "#/components/schemas/Thing" } } }
  /things/{id}:
    put:
      operationId: replaceThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      requestBody:
        required: true
        content:
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
    patch:
      operationId: patchThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      requestBody:
        required: true
        content:
          application/merge-patch+json: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
    delete:
      operationId: deleteThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "204": { description: none } }
    head:
      operationId: headThing
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "200": { description: ok } }
    options:
      operationId: thingOptions
      parameters:
        - { name: id, in: path, required: true, schema: { type: integer } }
      responses: { "204": { description: none } }
  /search:
    post:
      operationId: search
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema:
              type: object
              properties:
                ids: { type: array, items: { type: integer } }
                tags: { type: array, items: { type: string } }
                pipes: { type: array, items: { type: string } }
                filter: { type: object, additionalProperties: { type: string } }
                meta: { type: object, additionalProperties: true }
                q: { type: string }
            encoding:
              ids: { style: form, explode: false }
              pipes: { style: pipeDelimited }
              filter: { style: deepObject, explode: true }
              meta: { contentType: application/json }
      responses: { "204": { description: none } }
  /login:
    post:
      operationId: login
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema: { type: object, required: [user], properties: { user: { type: string }, roles: { type: array, items: { type: string } } } }
      responses: { "204": { description: none } }
  /upload:
    post:
      operationId: upload
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema:
              type: object
              required: [file]
              properties:
                file: { type: string, format: binary }
                name: { type: string }
                tags: { type: array, items: { type: string } }
                meta: { type: object, properties: { a: { type: integer } } }
            encoding:
              meta: { contentType: application/json }
      responses: { "204": { description: none } }
  /raw:
    put:
      operationId: putRaw
      requestBody:
        required: true
        content:
          application/octet-stream: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
  /text:
    post:
      operationId: postText
      requestBody:
        required: true
        content:
          text/plain: { schema: { type: string } }
      responses: { "204": { description: none } }
  /pick:
    post:
      operationId: pick
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema: { type: object, required: [file], properties: { file: { type: string, format: binary } } }
          application/json: { schema: { $ref: "#/components/schemas/Thing" } }
          application/x-www-form-urlencoded: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
  /mixed:
    post:
      operationId: mixed
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema: { $ref: "#/components/schemas/Mixed" }
            encoding:
              ids: { explode: false }
              link: { allowReserved: true }
          multipart/form-data:
            schema: { $ref: "#/components/schemas/Mixed" }
            encoding:
              meta: { contentType: application/json }
      responses: { "204": { description: none } }
  /nested:
    post:
      operationId: nested
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema:
              type: object
              properties:
                meta: { type: object }
                rows: { type: array, items: { type: object } }
                deep: { type: object }
                flat: { type: object }
            encoding:
              deep: { style: deepObject, explode: true }
              flat: { style: form, explode: true }
      responses: { "204": { description: none } }
  /parts:
    post:
      operationId: parts
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema:
              type: object
              properties:
                image: { type: string, format: binary }
                note: { type: string }
                doc: { type: string }
                custom: { type: object }
            encoding:
              image: { contentType: image/png, headers: { X-Trace: { schema: { type: string } } } }
              note: { contentType: text/plain }
              doc: { contentType: application/xml }
              custom: { contentType: application/xml }
      responses: { "204": { description: none } }
  /ref-upload:
    post:
      operationId: refUpload
      requestBody: { $ref: "#/components/requestBodies/RefUpload" }
      responses: { "204": { description: none } }
  /zip:
    put:
      operationId: putZip
      requestBody:
        required: true
        content:
          application/zip: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
  /image:
    put:
      operationId: putImage
      requestBody:
        required: true
        content:
          image/*: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
  /any:
    put:
      operationId: putAny
      requestBody:
        required: true
        content:
          "*/*": { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
  /bag:
    post:
      operationId: sendBag
      requestBody:
        required: true
        content:
          application/x-www-form-urlencoded:
            schema: { type: object, additionalProperties: true }
            encoding:
              deep: { style: deepObject, explode: true }
      responses: { "204": { description: none } }
  /echo/{id}:
    get:
      operationId: echo
      parameters:
        - { name: id, in: path, required: true, schema: { type: object } }
        - { name: X-Filter, in: header, schema: { type: object } }
        - { name: pick, in: cookie, schema: { type: array, items: { type: object } } }
      responses: { "204": { description: none } }
  /vendor:
    post:
      operationId: sendVendor
      requestBody:
        required: true
        content:
          text/vnd.x+xml: { schema: { $ref: "#/components/schemas/Thing" } }
      responses: { "204": { description: none } }
  /trace:
    trace:
      operationId: traceThing
      responses: { "200": { description: ok } }
components:
  requestBodies:
    RefUpload:
      required: true
      content:
        multipart/form-data:
          schema: { $ref: "#/components/schemas/Upload" }
          encoding:
            tags: { explode: false }
  schemas:
    Thing: { type: object, required: [name], properties: { name: { type: string }, size: { type: integer } } }
    Mixed:
      type: object
      properties:
        ids: { type: array, items: { type: integer } }
        meta: { type: object }
        link: { type: string }
    Upload:
      type: object
      required: [file]
      properties:
        file: { type: string, format: binary }
        photo: { type: string, contentMediaType: image/png }
        scan: { type: string, contentMediaType: image/png, contentEncoding: base64 }
        tags: { type: array, items: { type: string } }
`;

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

const runtimes = { gen: true, axios: { transport: "axios" } } as const;

before(() => {
  symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
  writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
  writeFileSync(path.join(dir, "bodies.yaml"), bodiesSpec);
  for (const [output, client] of Object.entries(runtimes)) {
    const config = `${output}.config.json`;
    writeFileSync(
      path.join(dir, config),
      JSON.stringify({
        input: "bodies.yaml",
        output: { path: output, extension: { ".ts": ".ts" } },
        plugins: { ts: true, client },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--config", config, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.doesNotMatch(generated.stderr + generated.stdout, /skipped/);
    for (const file of tsFiles(path.join(dir, output))) {
      writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    }
  }
});

const callSite = `
import { putImage, putZip, refUpload, createThing, deleteThing, headThing, login, patchThing, pick, postText, putRaw, replaceThing, search, thingOptions, upload } from "./gen/clients/index.ts";
import type { Thing } from "./gen/types.ts";

export async function calls(): Promise<void> {
  const made: Thing = (await createThing({ body: { name: "a" } })).data;
  await replaceThing({ path: { id: 1 }, body: { name: "b", size: 2 } });
  await patchThing({ path: { id: 1 }, body: { name: "c" } });
  await deleteThing({ path: { id: 1 } });
  await headThing({ path: { id: 1 } });
  await thingOptions({ path: { id: 1 } });
  await search({ body: { ids: [1, 2], tags: ["x"], filter: { a: "b" }, meta: { deep: true }, q: "z" } });
  await login({ body: { user: "ada" } });
  await upload({ body: { file: new File(["hi"], "hi.txt"), tags: ["a", "b"], meta: { a: 1 } } });
  await upload({ body: { file: new Blob(["hi"]) } });
  await putRaw({ body: new Blob([new Uint8Array([1, 2])]) });
  await postText({ body: "hello" });
  await pick({ body: { name: "json" } });
  await pick({ body: { name: "json" }, contentType: "application/json" });
  await pick({ body: { file: new Blob(["x"]) }, contentType: "multipart/form-data" });
  await pick({ body: { name: "form" }, contentType: { request: "application/x-www-form-urlencoded" } });
  void made;
  await refUpload({ body: { file: new Blob(["x"]), photo: new Blob(["y"]), scan: "aGk=" } });
  await putZip({ body: new Blob(["x"]) });
  await putImage({ body: new Blob(["x"]) });
  // @ts-expect-error
  await refUpload({ body: { file: "not a file" } });
  // @ts-expect-error
  await putZip({ body: "text" });

  // @ts-expect-error
  await createThing({ body: { size: 1 } });
  // @ts-expect-error
  await createThing({});
  // @ts-expect-error
  await upload({ body: { file: "not a file" } });
  // @ts-expect-error
  await putRaw({ body: { not: "binary" } });
  // @ts-expect-error
  await postText({ body: 1 });
  // @ts-expect-error
  await pick({ body: { file: new Blob(["x"]) } });
  // @ts-expect-error
  await pick({ body: { name: "json" }, contentType: "multipart/form-data" });
  // @ts-expect-error
  await deleteThing({ path: { id: 1 }, body: { name: "x" } });
}
`;

test("call sites for every body kind type-check under tsc --strict", () => {
  writeFileSync(path.join(dir, "check.mts"), callSite);
  writeFileSync(path.join(dir, "check-axios.mts"), callSite.replaceAll("./gen/", "./axios/"));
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
      "check.mts",
      "check-axios.mts",
      ...tsFiles(path.join(dir, "gen")),
      ...tsFiles(path.join(dir, "axios")),
    ],
    { cwd: dir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});

type Received = { method: string; url: string; headers: Record<string, string | string[] | undefined>; body: Buffer };

async function server(output: string): Promise<{ api: any; received: Received[] }> {
  const received: Received[] = [];
  const http = createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on("data", (chunk: Buffer) => chunks.push(chunk));
    request.on("end", () => {
      received.push({ method: request.method ?? "", url: request.url ?? "", headers: request.headers, body: Buffer.concat(chunks) });
      if (request.url === "/things" && request.method === "POST") {
        response.writeHead(201, { "content-type": "application/json" });
        response.end(Buffer.concat(chunks));
        return;
      }
      response.writeHead(request.method === "HEAD" ? 200 : 204);
      response.end();
    });
  });
  await new Promise<void>((resolve) => http.listen(0, "127.0.0.1", resolve));
  after(() => http.close());
  const { port } = http.address() as AddressInfo;
  const api = await import(pathToFileURL(path.join(dir, output, "clients", "index.ts")).href);
  api.client.setConfig({ baseURL: `http://127.0.0.1:${port}` });
  return { api, received };
}

async function formData(received: Received): Promise<FormData> {
  const headers = new Headers();
  for (const [key, value] of Object.entries(received.headers)) {
    if (typeof value === "string") headers.set(key, value);
  }
  return new Request("http://local/", { method: "POST", headers, body: new Uint8Array(received.body) }).formData();
}

function lastForm(received: Received[]): Promise<FormData> {
  return formData(received[received.length - 1]!);
}

for (const output of Object.keys(runtimes)) {
  test(`JSON bodies are sent with their media type for POST, PUT and PATCH, and other methods send none (${output})`, async () => {
    const { api, received } = await server(output);

    const made = await api.createThing({ body: { name: "a", size: 1 } });
    assert.equal(made.status, 201);
    assert.deepEqual(made.data, { name: "a", size: 1 });
    await api.replaceThing({ path: { id: 7 }, body: { name: "b" } });
    await api.patchThing({ path: { id: 7 }, body: { name: "c" } });
    await api.deleteThing({ path: { id: 7 } });
    const head = await api.headThing({ path: { id: 7 } });
    assert.equal(head.status, 200);
    await api.thingOptions({ path: { id: 7 } });

    assert.deepEqual(
      received.map(({ method, url, headers, body }) => [method, url, headers["content-type"], body.toString()]),
      [
        ["POST", "/things", "application/json", '{"name":"a","size":1}'],
        ["PUT", "/things/7", "application/json", '{"name":"b"}'],
        ["PATCH", "/things/7", "application/merge-patch+json", '{"name":"c"}'],
        ["DELETE", "/things/7", undefined, ""],
        ["HEAD", "/things/7", undefined, ""],
        ["OPTIONS", "/things/7", undefined, ""],
      ],
    );
  });

  test(`urlencoded bodies follow the spec's encoding styles and default to exploded form (${output})`, async () => {
    const { api, received } = await server(output);

    await api.search({
      body: { ids: [1, 2], tags: ["a b", "c"], pipes: ["x", "y"], filter: { color: "red" }, meta: { deep: [1] }, q: "a&b=c", skip: undefined },
    });
    await api.login({ body: { user: "ada l", roles: ["x", "y"] } });
    await api.search({ body: { ids: [3, 4] }, styles: { body: { ids: { explode: true } } } });

    assert.deepEqual(
      received.map(({ headers }) => headers["content-type"]),
      ["application/x-www-form-urlencoded", "application/x-www-form-urlencoded", "application/x-www-form-urlencoded"],
    );
    const search = new URLSearchParams(received[0].body.toString());
    assert.deepEqual([...search], [
      ["ids", "1,2"],
      ["tags", "a b"],
      ["tags", "c"],
      ["pipes", "x|y"],
      ["filter[color]", "red"],
      ["meta", '{"deep":[1]}'],
      ["q", "a&b=c"],
    ]);
    assert.deepEqual([...new URLSearchParams(received[1].body.toString())], [
      ["user", "ada l"],
      ["roles", "x"],
      ["roles", "y"],
    ]);
    assert.deepEqual([...new URLSearchParams(received[2].body.toString())], [
      ["ids", "3"],
      ["ids", "4"],
    ]);
  });

  test(`multipart bodies send files, arrays and JSON parts, and let the runtime set the boundary (${output})`, async () => {
    const { api, received } = await server(output);

    await api.upload({
      body: { file: new File(["hello"], "hello.txt", { type: "text/plain" }), name: "greeting", tags: ["a", "b"], meta: { a: 1 } },
    });

    assert.match(String(received[0].headers["content-type"]), /^multipart\/form-data; boundary=/);
    const form = await formData(received[0]);
    const file = form.get("file") as File;
    assert.equal(file.name, "hello.txt");
    assert.equal(await file.text(), "hello");
    assert.equal(form.get("name"), "greeting");
    assert.deepEqual(form.getAll("tags"), ["a", "b"]);
    const meta = form.get("meta") as File;
    assert.equal(meta.type, "application/json");
    assert.deepEqual(JSON.parse(await meta.text()), { a: 1 });
  });

  test(`binary and text bodies are sent as they are with their media type (${output})`, async () => {
    const { api, received } = await server(output);

    await api.putRaw({ body: new Blob([new Uint8Array([0, 1, 254, 255])]) });
    await api.putRaw({ body: new Uint8Array([9, 8]).buffer });
    await api.postText({ body: "plain words" });

    assert.equal(received[0].headers["content-type"], "application/octet-stream");
    assert.deepEqual([...received[0].body], [0, 1, 254, 255]);
    assert.deepEqual([...received[1].body], [9, 8]);
    assert.equal(received[2].headers["content-type"], "text/plain");
    assert.equal(received[2].body.toString(), "plain words");
  });

  test(`an operation with several request content types sends the one the caller picks (${output})`, async () => {
    const { api, received } = await server(output);

    await api.pick({ body: { name: "json" } });
    await api.pick({ body: { file: new Blob(["x"]) }, contentType: "multipart/form-data" });
    await api.pick({ body: { name: "form" }, contentType: { request: "application/x-www-form-urlencoded" } });

    assert.equal(received[0].headers["content-type"], "application/json");
    assert.equal(received[0].body.toString(), '{"name":"json"}');
    assert.match(String(received[1].headers["content-type"]), /^multipart\/form-data; boundary=/);
    assert.equal(await ((await formData(received[1])).get("file") as File).text(), "x");
    assert.equal(received[2].headers["content-type"], "application/x-www-form-urlencoded");
    assert.equal(received[2].body.toString(), "name=form");
  });

  test(`an explicit undefined content type keeps the default one (${output})`, async () => {
    const { api, received } = await server(output);

    await api.upload({ body: { file: new Blob(["x"]) }, contentType: undefined });

    assert.match(String(received[0]!.headers["content-type"]), /^multipart\/form-data; boundary=/);
  });

  test(`a client made with createClient or setConfig still encodes forms (${output})`, async () => {
    const { api, received } = await server(output);
    const baseURL = api.client.getConfig().baseURL;
    const own = api.createClient({ baseURL });

    await api.upload({ client: own, body: { file: new Blob(["x"]) } });
    own.setConfig({ mediaTypes: {} });
    await api.login({ client: own, body: { user: "ada" } });

    assert.match(String(received[0]!.headers["content-type"]), /^multipart\/form-data; boundary=/);
    assert.equal(await ((await formData(received[0]!)).get("file") as File).text(), "x");
    assert.equal(received[1]!.body.toString(), "user=ada");
  });

  test(`urlencoded objects are never sent as [object Object] (${output})`, async () => {
    const { api, received } = await server(output);

    await api.nested({
      body: { meta: { a: { b: 1 } }, rows: [{ n: 1 }, { n: 2 }], deep: { a: { b: "c" } }, flat: { x: { y: 1 } } },
    });

    assert.deepEqual([...new URLSearchParams(received[0]!.body.toString())], [
      ["meta", '{"a":{"b":1}}'],
      ["rows", '{"n":1}'],
      ["rows", '{"n":2}'],
      ["deep[a][b]", "c"],
      ["x", '{"y":1}'],
    ]);
  });

  test(`each media type uses its own encoding (${output})`, async () => {
    const { api, received } = await server(output);
    const body = { ids: [1, 2], meta: { a: 1 }, link: "a/b?c" };

    await api.mixed({ body });
    await api.mixed({ body, contentType: "multipart/form-data" });

    assert.equal(received[0]!.body.toString(), "ids=1,2&meta=%7B%22a%22%3A1%7D&link=a/b?c");
    const form = await formData(received[1]!);
    assert.deepEqual(form.getAll("ids"), ["1", "2"]);
    assert.equal(form.get("link"), "a/b?c");
    assert.equal((form.get("meta") as File).type, "application/json");
  });

  test(`a multipart part is labelled with its encoding content type (${output})`, async () => {
    const { api, received } = await server(output);

    await api.parts({ body: { image: new Blob(["png"]), note: "hi", doc: "<a/>" } });
    const form = await lastForm(received);
    assert.equal((form.get("image") as File).type, "image/png");
    assert.equal(form.get("note"), "hi");
    assert.equal((form.get("doc") as File).type, "application/xml");
    assert.equal(await (form.get("doc") as File).text(), "<a/>");

    await assert.rejects(api.parts({ body: { custom: { a: 1 } } }), /Cannot encode the body as application\/xml/);
    assert.equal(received.length, 1);

    await api.parts({ body: { custom: { a: 1 } }, mediaTypes: { "application/xml": { encode: () => "<a>1</a>" } } });
    const custom = (await lastForm(received)).get("custom") as File;
    assert.equal(custom.type, "application/xml");
    assert.equal(await custom.text(), "<a>1</a>");
  });

  test(`a wildcard media type is never sent as the Content-Type (${output})`, async () => {
    const { api, received } = await server(output);

    await api.putImage({ body: new Blob(["x"], { type: "image/gif" }) });
    await api.putImage({ body: new Blob(["y"]) });
    await assert.rejects(api.putAny({ body: { name: "a" } }), /concrete contentType/);
    await api.putAny({ body: { name: "a" }, contentType: "application/json" });

    assert.deepEqual(
      received.map(({ headers, body }) => [headers["content-type"], body.toString()]),
      [
        ["image/gif", "x"],
        [undefined, "y"],
        ["application/json", '{"name":"a"}'],
      ],
    );
  });

  test(`an object is not JSON-encoded for a media type the client has no encoder for (${output})`, async () => {
    const { api, received } = await server(output);

    await assert.rejects(api.sendVendor({ body: { name: "a" } }), /Cannot encode the body as text\/vnd\.x\+xml/);
    assert.equal(received.length, 0);
    await api.sendVendor({ body: "<a/>" });
    assert.equal(received[0]!.headers["content-type"], "text/vnd.x+xml");
  });

  test(`binary files of referenced and component request bodies are sent as bytes (${output})`, async () => {
    const { api, received } = await server(output);

    await api.refUpload({ body: { file: new Blob(["f"]), photo: new Blob(["p"]), tags: ["a", "b"] } });

    const form = await formData(received[0]!);
    assert.equal(await (form.get("file") as File).text(), "f");
    assert.equal(await (form.get("photo") as File).text(), "p");
    assert.deepEqual(form.getAll("tags"), ["a,b"]);
  });

  test(`no function is written for TRACE (${output})`, async () => {
    const { api } = await server(output);

    assert.equal(api.traceThing, undefined);
  });

  test(`a Blob in a urlencoded or JSON value is refused instead of being sent as {} (${output})`, async () => {
    const { api, received } = await server(output);
    const blob = new Blob(["x"]);

    for (const body of [{ a: blob }, { a: [blob] }, { a: { b: blob } }, { deep: { b: blob } }, { a: new Uint8Array([1]) }]) {
      await assert.rejects(api.sendBag({ body }), /binary data/);
    }
    await assert.rejects(api.createThing({ body: { name: "a", extra: blob } }), /binary data/);
    assert.equal(received.length, 0);
  });

  test(`objects nested in path, header and cookie values are sent as JSON (${output})`, async () => {
    const { api, received } = await server(output);

    await api.echo({ path: { id: { a: { b: 1 } } }, headers: { "X-Filter": { c: [1] } }, cookies: { pick: [{ d: 1 }] } });

    assert.equal(decodeURIComponent(received[0]!.url), '/echo/a,{"b":1}');
    assert.equal(received[0]!.headers["x-filter"], "c,[1]");
    assert.equal(decodeURIComponent(String(received[0]!.headers["cookie"])), 'pick={"d":1}');
  });
}
