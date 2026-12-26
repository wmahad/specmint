import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

import { BuildError, createSpecmint, type CLIOptions } from "specmint";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

function folder(spec = "tiny.openapi.yaml") {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-api-")));
  after(() => rmSync(dir, { recursive: true, force: true }));
  copyFileSync(path.join(fixtures, spec), path.join(dir, "spec.yaml"));
  return dir;
}

test("a script generates from a config object and gets the written files and every finding", async () => {
  const root = folder("findings.openapi.yaml");
  const result = await createSpecmint(
    { input: "spec.yaml", output: { path: "gen" }, plugins: { ts: true, zod: true } },
    { root, plugins: ["zod"] },
  ).build();

  assert.deepEqual(result.files, [path.join(root, "gen", "zod.ts")]);
  assert.ok(existsSync(result.files[0]));
  assert.deepEqual(result.problems, [
    { message: "duplicate operationId `listPets`", location: 'paths["/owners"].get.operationId' },
  ]);
  assert.equal(result.warnings.length, 1);
  assert.match(result.warnings[0], /^zod\.ts imports its cycle types from types\.ts/);
  assert.deepEqual(result.notes[0], {
    message: "$ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it",
    location: "components.schemas.Pet.example",
  });
  assert.equal(result.notes.length, 5);
  for (const note of result.notes.slice(1)) {
    assert.equal(note.location, 'paths["/owners"].get');
    assert.match(note.message, /operation `listPets` both name the identifier `\w+`; the latter is emitted as `\w+_2`$/);
  }
  assert.deepEqual(result.configs, [{ files: result.files, skipped: false, problems: result.problems, warnings: result.warnings, notes: result.notes }]);
});

test("an unchanged second build is skipped and still lists the files", async () => {
  const root = folder();
  const specmint = createSpecmint({ input: "spec.yaml", output: { path: "gen" }, plugins: { ts: true } }, { root });
  await specmint.build();
  const again = await specmint.build();
  assert.deepEqual(again.files, [path.join(root, "gen", "types.ts")]);
  assert.equal(again.configs[0].skipped, true);
});

test("an array config builds every config and names each result", async () => {
  const root = folder();
  copyFileSync(path.join(fixtures, "parity.openapi.yaml"), path.join(root, "store.yaml"));
  const result = await createSpecmint(
    [
      { name: "pets", input: "spec.yaml", output: { path: "gen/pets" }, plugins: { ts: true } },
      { name: "store", input: "store.yaml", output: { path: "gen/store" }, plugins: { ts: true } },
    ],
    { root },
  ).build();
  assert.deepEqual(
    result.configs.map((build) => [build.name, build.files]),
    [
      ["pets", [path.join(root, "gen", "pets", "types.ts")]],
      ["store", [path.join(root, "gen", "store", "types.ts")]],
    ],
  );
});

test("a function config gets the options with watch off, and a promise config is awaited", async () => {
  const root = folder();
  let seen: CLIOptions | undefined;
  await createSpecmint(
    (options) => {
      seen = options;
      return Promise.resolve({ input: "spec.yaml", output: { path: "gen" }, plugins: { ts: true } });
    },
    { root, mode: "types" },
  ).build();
  assert.deepEqual(seen, { input: undefined, watch: false, logLevel: "silent", mode: "types", plugins: undefined, force: false });
  assert.ok(existsSync(path.join(root, "gen", "types.ts")));
});

test("a failing build rejects with the message the CLI prints", async () => {
  const root = folder();
  const config = { input: "missing.yaml", output: { path: "gen" }, plugins: { ts: true } };
  writeFileSync(path.join(root, "specmint.config.json"), JSON.stringify(config));
  const printed = spawnSync(process.execPath, [cli], { cwd: root, encoding: "utf8" });
  assert.equal(printed.status, 1);

  await assert.rejects(createSpecmint(config, { root }).build(), (err: Error) => {
    assert.equal(printed.stderr, `specmint: ${err.message}\n`);
    return true;
  });
});

test("an array config without a name rejects with the CLI's config error", async () => {
  const root = folder();
  const configs = [
    { name: "a", input: "spec.yaml", output: { path: "a" } },
    { input: "spec.yaml", output: { path: "b" } },
  ];
  writeFileSync(path.join(root, "specmint.config.json"), JSON.stringify(configs));
  const printed = spawnSync(process.execPath, [cli], { cwd: root, encoding: "utf8" });
  await assert.rejects(createSpecmint(configs as never, { root }).build(), (err: Error) => {
    assert.equal(printed.stderr, `specmint: ${err.message}\n`);
    assert.match(err.message, /configs\[1\] needs a name/);
    return true;
  });
});

test("the package's main entry is the programmatic API", () => {
  const manifest = JSON.parse(readFileSync(path.join(packageDir, "package.json"), "utf8")) as {
    exports: Record<string, { types: string; default: string }>;
  };
  assert.deepEqual(manifest.exports["."], { types: "./dist/index.d.mts", default: "./dist/index.mjs" });
});

const PARTIAL = [
  { name: "pets", input: "spec.yaml", output: { path: "gen/pets" }, plugins: { ts: true } },
  { name: "bad", input: "missing.yaml", output: { path: "gen/bad" }, plugins: { ts: true } },
];

test("a build with a failing config rejects with everything the others produced", async () => {
  const root = folder("findings.openapi.yaml");
  const error = await createSpecmint(PARTIAL, { root })
    .build()
    .then(
      () => assert.fail("the build resolved"),
      (err: unknown) => err,
    );

  assert.ok(error instanceof BuildError);
  assert.match(error.message, /^bad: /);
  assert.deepEqual(error.result.files, [path.join(root, "gen", "pets", "types.ts")]);
  assert.equal(error.result.problems.length, 1);
  assert.equal(error.result.notes.length, 5);
  assert.deepEqual(
    error.result.configs.map(({ name, files, error }) => ({ name, files: files.length, error })),
    [
      { name: "pets", files: 1, error: undefined },
      { name: "bad", files: 0, error: error.message },
    ],
  );
});

test("safeBuild resolves with the same result and the errors", async () => {
  const root = folder();
  const result = await createSpecmint(PARTIAL, { root }).safeBuild();

  assert.deepEqual(result.files, [path.join(root, "gen", "pets", "types.ts")]);
  assert.equal(result.errors.length, 1);
  assert.equal(result.configs[1].error, result.errors[0]);
});

test("a config value that can't reach specmint is an error, not dropped", async () => {
  const root = folder();
  const config = { input: "spec.yaml", output: { path: "gen", banner: () => "x" }, plugins: { ts: true } };

  await assert.rejects(createSpecmint(config as never, { root }).build(), /has a function at `banner`/);
  assert.ok(!existsSync(path.join(root, "gen")));
});

test("a one-element array names its config in the rejection", async () => {
  const root = folder();
  await assert.rejects(createSpecmint([PARTIAL[1]], { root }).build(), /^BuildError: bad: /);
});
