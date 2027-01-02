import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-output-folders-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pet:
    get:
      operationId: getPet
      responses: { "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Pet" } } } } }
components:
  schemas:
    Pet: { type: object, required: [name], properties: { name: { type: string } } }
`;

const folders = [".", "./", "gen", "../gen", "absolute"];
const layouts: Record<string, Record<string, string>> = {
  inside: { ts: "a/types.ts", zod: "zod.ts", faker: "f/factories.ts", client: "api" },
  outside: { ts: "../shared/types.ts", zod: "../shared/zod.ts", faker: "factories.ts", client: "../api" },
};

function project(name: string, folder: string, plugins: (output: string) => object) {
  const root = path.join(dir, name);
  const config = path.join(root, "app");
  mkdirSync(config, { recursive: true });
  const written = folder === "absolute" ? path.join(config, "deep", "gen") : folder;
  const output = path.resolve(config, written);
  writeFileSync(path.join(config, "spec.yaml"), spec);
  writeFileSync(
    path.join(config, "specmint.config.json"),
    JSON.stringify({ input: "spec.yaml", output: { path: written, defaultBanner: false, barrel: { type: "named" } }, plugins: plugins(output) }),
  );
  const run = spawnSync(process.execPath, [cli, "--force"], { cwd: config, encoding: "utf8" });
  const files = readdirSync(root, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".ts")).sort();
  return { root, run, files: Object.fromEntries(files.map((file) => [file, readFileSync(path.join(root, file), "utf8")])) };
}

for (const [index, folder] of folders.entries()) {
  for (const [layout, paths] of Object.entries(layouts)) {
    test(`output ${folder}: absolute plugin paths ${layout} it write the files of the relative ones`, () => {
      const [relative, absolute] = [false, true].map((isAbsolute) =>
        project(`${index}-${layout}-${isAbsolute}`, folder, (output) =>
          Object.fromEntries(Object.entries(paths).map(([plugin, place]) => [plugin, { output: { path: isAbsolute ? path.resolve(output, place) : place } }])),
        ),
      );
      for (const { root, run, files } of [relative, absolute]) {
        assert.equal(run.status, 0, run.stderr);
        assert.equal(run.stderr, "");
        const checked = spawnSync(
          tsc,
          ["--noEmit", "--strict", "--module", "esnext", "--moduleResolution", "bundler", "--target", "es2023", "--lib", "es2023,dom,dom.iterable", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", ...Object.keys(files)],
          { cwd: root, encoding: "utf8" },
        );
        assert.equal(checked.stdout + checked.stderr, "");
      }
      assert.deepEqual(absolute.files, relative.files);
    });
  }

  test(`output ${folder}: two plugins writing one file are an error`, () => {
    for (const [number, file] of ["x.ts", "../x.ts"].entries()) {
      for (const isFirstAbsolute of [true, false]) {
        const { run, files } = project(`${index}-shared-${number}-${isFirstAbsolute}`, folder, (output) => ({
          ts: { output: { path: isFirstAbsolute ? path.resolve(output, file) : file } },
          zod: { output: { path: isFirstAbsolute ? file : path.resolve(output, file) } },
        }));
        assert.equal(run.status, 1);
        assert.match(run.stderr, /plugins\.ts and plugins\.zod both write/);
        assert.deepEqual(files, {});
      }
    }
  });
}
