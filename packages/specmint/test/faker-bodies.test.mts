import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-faker-bodies-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /upload:
    post:
      operationId: up
      requestBody: { required: true, content: { multipart/form-data: { schema: { $ref: "#/components/schemas/Upload" } } } }
      responses: { "204": { description: none } }
  /doc:
    get:
      operationId: getDoc
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Doc" } } } }
  /node:
    post:
      operationId: node
      requestBody: { required: true, content: { multipart/form-data: { schema: { $ref: "#/components/schemas/Node" } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Node" } } } }
  /wrapped:
    post:
      operationId: wrapped
      requestBody:
        required: true
        content:
          multipart/form-data:
            schema:
              type: object
              required: [root, list, f, own]
              properties:
                root: { $ref: "#/components/schemas/Node" }
                list: { type: array, items: { $ref: "#/components/schemas/Node" } }
                f: { type: string, format: binary }
                own: { type: string, readOnly: true }
      responses: { "204": { description: none } }
  /tree:
    post:
      operationId: tree
      requestBody: { required: true, content: { multipart/form-data: { schema: { $ref: "#/components/schemas/Tree" } } } }
      responses: { "204": { description: none } }
  /chain:
    post:
      operationId: chain
      requestBody: { required: true, content: { application/json: { schema: { $ref: "#/components/schemas/Chain" } } } }
      responses: { "204": { description: none } }
  /plain:
    post:
      operationId: plain
      requestBody:
        required: true
        content:
          application/json:
            schema: { type: object, required: [own, name], properties: { own: { type: string, readOnly: true }, name: { type: string } } }
      responses: { "204": { description: none } }
  /zip:
    put:
      operationId: zip
      requestBody: { required: true, content: { application/zip: { schema: { $ref: "#/components/schemas/Archive" } } } }
      responses: { "204": { description: none } }
components:
  schemas:
    Upload: { type: object, required: [doc], properties: { doc: { $ref: "#/components/schemas/Doc" } } }
    Doc: { type: object, required: [file], properties: { file: { type: string, format: binary } } }
    Node:
      type: object
      required: [id, file]
      properties:
        id: { type: string, readOnly: true }
        file: { type: string, format: binary }
    Archive: { type: string, format: binary }
    Tree:
      type: object
      required: [file]
      properties:
        id: { type: string, readOnly: true }
        file: { type: string, format: binary }
        child: { $ref: "#/components/schemas/Tree" }
        kids: { type: array, items: { $ref: "#/components/schemas/Tree" } }
    Chain:
      type: object
      properties:
        id: { type: string, readOnly: true }
        next: { $ref: "#/components/schemas/Chain" }
`;

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

for (const stripReadonly of [true, false]) {
  test(`factories of binary request bodies type-check with stripReadonly ${stripReadonly}`, () => {
    const out = `gen-${stripReadonly}`;
    writeFileSync(path.join(dir, "spec.yaml"), spec);
    writeFileSync(
      path.join(dir, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: out, extension: { ".ts": ".ts" } },
        plugins: { ts: { stripReadonly }, client: true, faker: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: dir, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.equal(/request body of up refers to Doc/.test(generated.stderr + generated.stdout), !stripReadonly);
    for (const file of tsFiles(path.join(dir, out))) {
      writeFileSync(file, readFileSync(file, "utf8").replace("// @ts-nocheck\n", ""));
    }
    writeFileSync(
      path.join(dir, `${out}.mts`),
      `import { up, node, wrapped, zip, tree, chain, plain } from "./${out}/clients/index.ts";
import { createChainBody, createNodeBody, createPlainBody, createTreeBody, createUpBody, createWrappedBody, createZipBody } from "./${out}/factories.ts";
export async function calls(): Promise<void> {
  await up({ body: createUpBody() });
  await node({ body: createNodeBody() });
  await wrapped({ body: createWrappedBody() });
  await zip({ body: createZipBody() });
  await tree({ body: createTreeBody() });
  await chain({ body: createChainBody() });
  await plain({ body: createPlainBody() });
}
`,
    );
    const result = spawnSync(
      tsc,
      [
        "--noEmit", "--strict", "--module", "nodenext", "--moduleResolution", "nodenext",
        "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions",
        "--skipLibCheck", "--pretty", "false", "--types", "node",
        `${out}.mts`, ...tsFiles(path.join(dir, out)),
      ],
      { cwd: dir, encoding: "utf8" },
    );
    assert.equal(result.stdout + result.stderr, "");
  });
}
