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

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-mts-paths-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));
writeFileSync(
  path.join(dir, "spec.yaml"),
  `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /tree:
    get:
      operationId: getTree
      responses: { "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } } }
components:
  schemas:
    Tree: { oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/Tree" } }] }
`,
);

const names = { ts: "types", zod: "zod", faker: "factories", msw: "handlers" };
const settings = [
  { extension: undefined, ending: ".mts", resolutions: ["bundler"] },
  { extension: ".ts", ending: ".mts", resolutions: ["bundler", "nodenext"] },
  { extension: ".js", ending: ".mjs", resolutions: ["bundler", "nodenext"] },
];
const everything = ["ts", "zod", "faker", "msw"];
const everyImport = ["../types", "../zod", "./factories", "./types"];
const inline = { ts: { operations: "inline" } };
const mini = { zod: { mini: true, compile: true, typeGuards: true } };
const cases: { name: string; moved: string[]; imported: string[]; options?: Record<string, object>; contains?: RegExp }[] = [
  { name: "ts", moved: ["ts"], imported: ["../types", "./types"] },
  { name: "zod", moved: ["zod"], imported: ["../zod"] },
  { name: "faker", moved: ["faker"], imported: ["./factories"] },
  { name: "msw", moved: ["msw"], imported: [] },
  { name: "every plugin", moved: everything, imported: everyImport },
  { name: "every plugin, with inline operations,", moved: everything, imported: everyImport, options: inline, contains: /import type \* as types from '\.\.\/types\.m/ },
  { name: "every plugin, with Zod Mini and guards,", moved: everything, imported: everyImport, options: mini, contains: /from 'zod\/mini'[\s\S]*const isTree = / },
  { name: "every plugin, with inline operations and Zod Mini,", moved: everything, imported: everyImport, options: { ...inline, ...mini } },
];

for (const [index, { extension, ending, resolutions }] of settings.entries()) {
  for (const [number, { name, moved, imported, options, contains }] of cases.entries()) {
    test(`${name} at .mts with the import extension ${extension ?? "unset"} writes imports that resolve`, () => {
      const root = path.join(dir, `${index}-${number}`);
      mkdirSync(root);
      const placed = (plugin: keyof typeof names) => ({
        ...options?.[plugin],
        output: { path: `${names[plugin]}${moved.includes(plugin) ? ".mts" : ".ts"}` },
      });
      writeFileSync(
        path.join(root, "specmint.config.json"),
        JSON.stringify({
          input: "../spec.yaml",
          output: { path: "gen", defaultBanner: false, ...(extension && { extension: { ".ts": extension } }) },
          plugins: {
            ts: placed("ts"),
            zod: placed("zod"),
            faker: placed("faker"),
            msw: { ...placed("msw"), parser: "faker" },
            client: { validator: "zod" },
            reactQuery: { hooks: true },
          },
        }),
      );
      const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
      assert.equal(generated.status, 0, generated.stderr);
      const files = readdirSync(path.join(root, "gen"), { recursive: true, encoding: "utf8" })
        .filter((file) => /\.m?ts$/.test(file))
        .map((file) => path.join(root, "gen", file));
      const sources = files.map((file) => readFileSync(file, "utf8"));
      if (contains) assert.ok(sources.some((source) => contains.test(source)), `${contains}`);
      const specifiers = sources.flatMap((source) =>
        [...source.matchAll(/from '(\.[^']*\.m[^']*)'/g)].map(([, specifier]) => specifier),
      );
      assert.deepEqual([...new Set(specifiers)].sort(), imported.map((file) => `${file}${ending}`));
      for (const resolution of resolutions) {
        const checked = spawnSync(
          tsc,
          ["--noEmit", "--strict", "--module", resolution === "bundler" ? "esnext" : resolution, "--moduleResolution", resolution, "--target", "es2023", "--lib", "es2023,dom,dom.iterable", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", ...files],
          { cwd: root, encoding: "utf8" },
        );
        assert.equal(checked.stdout + checked.stderr, "", resolution);
      }
    });
  }
}
