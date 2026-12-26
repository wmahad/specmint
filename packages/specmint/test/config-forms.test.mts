import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

function project(config: string, name = "specmint.config.mjs") {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-forms-")));
  after(() => rmSync(dir, { recursive: true, force: true }));
  copyFileSync(path.join(fixtures, "tiny.openapi.yaml"), path.join(dir, "pets.yaml"));
  copyFileSync(path.join(fixtures, "parity.openapi.yaml"), path.join(dir, "store.yaml"));
  writeFileSync(path.join(dir, name), config);
  return dir;
}

function run(cwd: string, ...args: string[]) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd, encoding: "utf8" });
  return { code: result.status, stdout: result.stdout, stderr: result.stderr };
}

const TWO = `[
  { name: "pets", input: "pets.yaml", output: { path: "gen/pets" }, plugins: { ts: true } },
  { name: "store", input: "store.yaml", output: { path: "gen/store" }, plugins: { ts: true } },
]`;

test("an array of two configs with different inputs generates both and logs each by name", () => {
  const dir = project(`export default ${TWO};\n`);
  const { code, stdout, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.equal(
    stderr,
    "specmint: generating pets\nspecmint: generating store\nnote: array items are nullable, so the array can hold `null` entries; if the array itself can be null, put `nullable: true` on the array instead of on its `items` (at components.schemas.Entity.properties.type_ids.items)\n",
  );
  assert.deepEqual(stdout.trim().split("\n"), [
    path.join(dir, "gen", "pets", "types.ts"),
    path.join(dir, "gen", "store", "types.ts"),
  ]);
  assert.doesNotMatch(readFileSync(path.join(dir, "gen", "pets", "types.ts"), "utf8"), /GetNode/);
  assert.match(readFileSync(path.join(dir, "gen", "store", "types.ts"), "utf8"), /GetNode/);
});

test("an array in specmint.config.json works too", () => {
  const dir = project(
    JSON.stringify([
      { name: "pets", input: "pets.yaml", output: { path: "gen/pets" }, plugins: { ts: true } },
      { name: "store", input: "store.yaml", output: { path: "gen/store" }, plugins: { ts: true } },
    ]),
    "specmint.config.json",
  );
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.ok(existsSync(path.join(dir, "gen", "pets", "types.ts")));
  assert.ok(existsSync(path.join(dir, "gen", "store", "types.ts")));
});

test("a function config receives the CLI options", () => {
  const dir = project(
    [
      'import { writeFileSync } from "node:fs";',
      "export default (cli) => {",
      '  writeFileSync(new URL("./cli.json", import.meta.url), JSON.stringify(cli));',
      '  return { input: "pets.yaml", output: { path: cli.mode === "types" ? "types-only" : "gen" }, plugins: { ts: true } };',
      "};",
    ].join("\n"),
  );
  const { code, stderr } = run(dir, "--mode", "types", "--plugins", "ts", "-l", "silent", "--force");
  assert.equal(code, 0, stderr);
  assert.deepEqual(JSON.parse(readFileSync(path.join(dir, "cli.json"), "utf8")), {
    watch: false,
    logLevel: "silent",
    mode: "types",
    plugins: ["ts"],
    force: true,
  });
  assert.ok(existsSync(path.join(dir, "types-only", "types.ts")));
});

test("a promise config is awaited, and so is an async function returning an array", () => {
  const promised = project(
    'export default new Promise((resolve) => setTimeout(() => resolve({ input: "pets.yaml", output: { path: "gen" }, plugins: { ts: true } }), 10));\n',
  );
  assert.equal(run(promised).code, 0);
  assert.ok(existsSync(path.join(promised, "gen", "types.ts")));

  const asyncArray = project(`export default async () => ${TWO};\n`);
  const { code, stderr } = run(asyncArray);
  assert.equal(code, 0, stderr);
  assert.ok(existsSync(path.join(asyncArray, "gen", "store", "types.ts")));
});

test("a one-element array is still logged by its name", () => {
  const dir = project('export default [{ name: "pets", input: "pets.yaml", output: { path: "gen" }, plugins: { ts: true } }];\n');
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.equal(stderr, "specmint: generating pets\n");
  assert.match(run(dir, "validate").stdout, /^specmint: pets: /);
});

test("a config in an array without a name is a config error", () => {
  const dir = project(
    'export default [{ name: "pets", input: "pets.yaml", output: { path: "a" } }, { input: "store.yaml", output: { path: "b" } }];\n',
  );
  const { code, stderr } = run(dir);
  assert.equal(code, 1);
  assert.equal(stderr, "specmint: config: configs[1] needs a name: every config in an array has a unique `name`\n");
});

test("a failing config is reported by name and the others still generate", () => {
  const dir = project(
    `export default [
  { name: "pets", input: "missing.yaml", output: { path: "gen/pets" }, plugins: { ts: true } },
  { name: "store", input: "store.yaml", output: { path: "gen/store" }, plugins: { ts: true } },
];\n`,
  );
  const { code, stdout, stderr } = run(dir);
  assert.equal(code, 1);
  assert.match(stderr, /^specmint: generating pets\nspecmint: pets: /);
  assert.equal(stdout.trim(), path.join(dir, "gen", "store", "types.ts"));
});

test("a default export that is not a config names every accepted form", () => {
  const dir = project("export default 42;\n");
  const { code, stderr } = run(dir);
  assert.equal(code, 1);
  assert.match(stderr, /must be a config object or an array of named configs, or a function or promise that returns one\./);
});

test("validate checks every config in an array and names each", () => {
  const dir = project(`export default ${TWO};\n`);
  const { code, stdout } = run(dir, "validate");
  assert.equal(code, 0);
  assert.equal(
    stdout,
    `specmint: pets: ${path.join(dir, "pets.yaml")} is valid\nspecmint: store: ${path.join(dir, "store.yaml")} is valid\n`,
  );
});

test("defineConfig types every config form", () => {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-forms-types-")));
  after(() => rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, "forms.mts");
  writeFileSync(
    file,
    [
      `import { defineConfig, type CLIOptions, type Config, type NamedConfig } from ${JSON.stringify(path.join(packageDir, "src", "index.mts"))};`,
      'const single: { input: "a.yaml" } = defineConfig({ input: "a.yaml", output: { path: "gen" } });',
      "const many = defineConfig([",
      '  { name: "a", input: "a.yaml", output: { path: "a" } },',
      '  { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true } },',
      "]);",
      'const names: readonly ["a", "b"] = [many[0].name, many[1].name] as const;',
      "const fromCli = defineConfig((cli: CLIOptions) => ({ input: \"a.yaml\", output: { path: cli.watch ? \"w\" : \"gen\" } }));",
      'const arrayFromCli = defineConfig((cli) => [{ name: "a", input: "a.yaml", output: { path: cli.logLevel } }]);',
      'const promised = defineConfig(Promise.resolve<Config>({ input: "a.yaml", output: { path: "gen" } }));',
      'const asyncArray = defineConfig(async (): Promise<NamedConfig[]> => [{ name: "a", input: "a.yaml", output: { path: "gen" } }]);',
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" } }, { input: "b.yaml", output: { path: "b" } }]);',
      "// @ts-expect-error",
      'defineConfig(() => [{ input: "a.yaml", output: { path: "a" } }]);',
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" }, typo: 1 }]);',
      "// @ts-expect-error",
      'defineConfig(() => ({ input: "a.yaml", output: { path: "a" }, typo: 1 }));',
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { faker: true } }]);',
      "const full = defineConfig([",
      '  { name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true } },',
      '  { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true, faker: true, msw: { parser: "faker" } } },',
      '  { name: "c", input: "c.yaml", output: { path: "c" }, plugins: { ts: true, client: { validator: false } } },',
      "]);",
      'const one = defineConfig([{ name: "x", input: "a", output: { path: "o" }, plugins: { ts: true } }]);',
      'const promisedFull = defineConfig(Promise.resolve({ input: "a.yaml", output: { path: "gen" }, plugins: { ts: true, faker: true, msw: { parser: "faker" } }, include: [{ type: "tag", pattern: /a/ }] }));',
      'const promisedArray = defineConfig(Promise.resolve([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true, msw: true } }, { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true } }]));',
      'const fromCliFull = defineConfig(() => [{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true, faker: true, msw: { parser: "faker" } } }, { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true } }]);',
      'const asyncFull = defineConfig(async () => ({ input: "a.yaml", output: { path: "a" }, plugins: { ts: true, faker: true, msw: { parser: "faker" } } }));',
      "declare const typedArray: NamedConfig[];",
      "const fromVariable = defineConfig(typedArray);",
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true } }, { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true, nope: true } }]);',
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true } }, { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { msw: true } }]);',
      "// @ts-expect-error",
      'defineConfig([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { ts: true } }, { name: "b", input: "b.yaml", output: { path: "b" }, plugins: { ts: true }, bogus: 1 }]);',
      "// @ts-expect-error",
      'defineConfig(Promise.resolve({ input: "a.yaml", output: { path: "a" }, bogus: 1 }));',
      "// @ts-expect-error",
      'defineConfig(Promise.resolve({ input: "a.yaml", output: { path: "a" }, plugins: { msw: true } }));',
      "// @ts-expect-error",
      'defineConfig(Promise.resolve([{ name: "a", input: "a.yaml", output: { path: "a" }, plugins: { faker: true } }]));',
      "// @ts-expect-error",
      'defineConfig(async () => ({ input: "a.yaml", output: { path: "a" }, plugins: { msw: true } }));',
      "// @ts-expect-error",
      'defineConfig(async () => [{ name: "a", input: "a.yaml", output: { path: "a" }, bogus: 1 }]);',
      "export { single, names, fromCli, arrayFromCli, promised, asyncArray, full, one, promisedFull, promisedArray, fromCliFull, asyncFull, fromVariable };",
    ].join("\n"),
  );
  const result = spawnSync(
    tsc,
    [
      "--ignoreConfig",
      "--noEmit",
      "--strict",
      "--module", "nodenext",
      "--moduleResolution", "nodenext",
      "--target", "es2023",
      "--allowImportingTsExtensions",
      "--skipLibCheck",
      "--types", "node",
      "--pretty", "false",
      "--noErrorTruncation",
      file,
    ],
    { cwd: packageDir, encoding: "utf8" },
  );
  assert.equal(result.stdout + result.stderr, "");
  assert.equal(result.status, 0);
});
