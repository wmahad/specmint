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
const importers: Record<string, string[]> = {
  ts: ["../types", "./types"],
  zod: ["../zod"],
  faker: ["./factories"],
  msw: [],
  "ts,zod,faker,msw": ["../types", "../zod", "./factories", "./types"],
};

for (const [index, { extension, ending, resolutions }] of settings.entries()) {
  for (const [moved, imported] of Object.entries(importers)) {
    test(`${moved} at .mts with the import extension ${extension ?? "unset"} writes imports that resolve`, () => {
      const root = path.join(dir, `${index}-${moved.replaceAll(",", "-")}`);
      mkdirSync(root);
      const output = (plugin: keyof typeof names) => ({
        path: `${names[plugin]}${moved.split(",").includes(plugin) ? ".mts" : ".ts"}`,
      });
      writeFileSync(
        path.join(root, "specmint.config.json"),
        JSON.stringify({
          input: "../spec.yaml",
          output: { path: "gen", defaultBanner: false, ...(extension && { extension: { ".ts": extension } }) },
          plugins: {
            ts: { output: output("ts") },
            zod: { output: output("zod") },
            faker: { output: output("faker") },
            msw: { output: output("msw"), parser: "faker" },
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
      const specifiers = files.flatMap((file) =>
        [...readFileSync(file, "utf8").matchAll(/from '(\.[^']*\.m[^']*)'/g)].map(([, specifier]) => specifier),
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
