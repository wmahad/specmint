import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

function project(extra: Record<string, unknown> = {}) {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-cli-")));
  mkdirSync(path.join(dir, "settings"));
  mkdirSync(path.join(dir, "elsewhere"));
  copyFileSync(path.join(fixtures, "tiny.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
  const config = {
    input: "spec.yaml",
    cache: { dir: ".cache" },
    output: { path: "gen" },
    plugins: { ts: true, faker: { seed: 2 }, msw: { parser: "faker" } },
    ...extra,
  };
  writeFileSync(path.join(dir, "settings", "specmint.config.json"), JSON.stringify(config));
  return dir;
}

function run(cwd: string, ...args: string[]) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd, encoding: "utf8" });
  return { code: result.status, stdout: result.stdout, stderr: result.stderr };
}

test("--help lists every flag", () => {
  const { code, stdout } = run(packageDir, "--help");
  assert.equal(code, 0);
  for (const flag of ["validate", "--config", "--log-level", "--mode", "--plugins", "--force", "--timings", "--watch", "--version", "--help", "input"]) {
    assert.match(stdout, new RegExp(flag), `${flag} missing from --help`);
  }
});

test("-c from another folder reads and writes the paths the config's folder would", () => {
  const dir = project();
  const { code, stdout } = run(path.join(dir, "elsewhere"), "-c", "../settings/specmint.config.json");
  assert.equal(code, 0);
  assert.deepEqual(stdout.trim().split("\n"), [
    path.join(dir, "settings", "gen", "types.ts"),
    path.join(dir, "settings", "gen", "factories.ts"),
    path.join(dir, "settings", "gen", "handlers.ts"),
  ]);
});

test("root replaces the config's folder as the base for relative paths", () => {
  const dir = project({ root: "../app" });
  mkdirSync(path.join(dir, "app"));
  copyFileSync(path.join(fixtures, "tiny.openapi.yaml"), path.join(dir, "app", "spec.yaml"));
  const { code } = run(path.join(dir, "elsewhere"), "-c", "../settings/specmint.config.json");
  assert.equal(code, 0);
  assert.ok(existsSync(path.join(dir, "app", "gen", "types.ts")));
});

test("an unchanged spec is skipped and --force writes it again", () => {
  const dir = project();
  const elsewhere = path.join(dir, "elsewhere");
  run(elsewhere, "-c", "../settings/specmint.config.json");

  const skipped = run(elsewhere, "-c", "../settings/specmint.config.json");
  assert.equal(skipped.stdout, "", "a skipped run writes nothing, so it lists no files");
  assert.match(skipped.stderr, /\(unchanged, skipped emit\)/);

  const forced = run(elsewhere, "-c", "../settings/specmint.config.json", "--force", "--timings");
  assert.equal(forced.stdout.trim().split("\n").length, 3);
  assert.match(forced.stderr, /^specmint: fetch=[\d.]+ms .* total=[\d.]+ms /);
});

test("the input argument replaces the config's input", () => {
  const dir = project();
  const parity = path.join(fixtures, "parity.openapi.yaml");
  const { code } = run(dir, "-c", "settings/specmint.config.json", parity, "--plugins", "ts");
  assert.equal(code, 0);
  const types = spawnSync("grep", ["-c", "GetNode", path.join(dir, "settings", "gen", "types.ts")], { encoding: "utf8" });
  assert.ok(Number(types.stdout) > 0, "types come from parity.openapi.yaml");
});

test("a spec passed on the command line resolves from the current folder", () => {
  const dir = project();
  copyFileSync(path.join(fixtures, "parity.openapi.yaml"), path.join(dir, "elsewhere", "parity.yaml"));
  const { code } = run(path.join(dir, "elsewhere"), "-c", "../settings/specmint.config.json", "parity.yaml", "--plugins", "ts");
  assert.equal(code, 0);
  const types = spawnSync("grep", ["-c", "GetNode", path.join(dir, "settings", "gen", "types.ts")], { encoding: "utf8" });
  assert.ok(Number(types.stdout) > 0, "types come from elsewhere/parity.yaml");
});

test("silent prints nothing and a bad flag value names the allowed ones", () => {
  const dir = project();
  const silent = run(dir, "-c", "settings/specmint.config.json", "-l", "silent");
  assert.deepEqual([silent.code, silent.stdout, silent.stderr], [0, "", ""]);

  const loud = run(dir, "-c", "settings/specmint.config.json", "-l", "loud");
  assert.equal(loud.code, 1);
  assert.match(loud.stderr, /unknown log level `loud` \(expected silent, info or debug\)/);

  const unknown = run(dir, "--bogus");
  assert.equal(unknown.code, 2);
  assert.match(unknown.stderr, /specmint --help/);
});

test("a RegExp filter pattern reaches the native core with its case-insensitive flag", () => {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-filter-")));
  copyFileSync(path.join(fixtures, "filters.openapi.yaml"), path.join(dir, "spec.yaml"));
  writeFileSync(
    path.join(dir, "specmint.config.mjs"),
    [
      "export default {",
      '  input: "spec.yaml",',
      '  output: { path: "gen" },',
      '  include: [{ type: "tag", pattern: /^PETS$/i }],',
      '  exclude: [{ type: "operationId", pattern: /^list/ }],',
      "  plugins: { ts: true },",
      "};",
    ].join("\n"),
  );
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  const types = readFileSync(path.join(dir, "gen", "types.ts"), "utf8");
  assert.match(types, /CreatePet/);
  assert.doesNotMatch(types, /ListPets|Order|Inventory/);
});

test("a plain JS config with a plugin dependency off fails with the same message", () => {
  const dependencies = JSON.parse(readFileSync(path.join(packageDir, "test", "plugin-dependencies.json"), "utf8")) as {
    plugins: Record<string, unknown>;
    error: string | null;
  }[];
  for (const { plugins, error } of dependencies.filter((dependency) => dependency.error !== null)) {
    const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-dependency-")));
    const config = { input: "spec.yaml", output: { path: "gen" }, plugins };
    writeFileSync(path.join(dir, "specmint.config.mjs"), `export default ${JSON.stringify(config)};\n`);
    const { code, stderr } = run(dir);
    assert.equal(code, 1, JSON.stringify(plugins));
    assert.equal(stderr.trim(), `specmint: ${error}`, JSON.stringify(plugins));
  }
});

test("a spec with problems still generates and warns about each one with its location", () => {
  const dir = project();
  copyFileSync(path.join(fixtures, "broken.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
  const { code, stdout, stderr } = run(dir, "-c", "settings/specmint.config.json", "--plugins", "ts");
  assert.equal(code, 0);
  assert.equal(stdout.trim(), path.join(dir, "settings", "gen", "types.ts"));
  assert.match(stderr, /^warning: duplicate operationId `listPets` \(at paths\["\/owners"\]\.get\.operationId\)$/m);
  assert.match(stderr, /^warning: unresolved \$ref `#\/components\/schemas\/Owner` .* \(at paths\["\/owners"\]\.get\.responses/m);

  const silent = run(dir, "-c", "settings/specmint.config.json", "--plugins", "ts", "--force", "-l", "silent");
  assert.deepEqual([silent.code, silent.stderr], [0, ""]);
});

test("strict validation fails the run on a spec with problems", () => {
  const dir = project({ adapter: { validate: "strict" } });
  copyFileSync(path.join(fixtures, "broken.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
  const { code, stdout, stderr } = run(dir, "-c", "settings/specmint.config.json");
  assert.equal(code, 1);
  assert.equal(stdout, "");
  assert.match(stderr, /OpenAPI validation failed with 2 problem\(s\)/);
  assert.ok(!existsSync(path.join(dir, "settings", "gen")));
});

test("validate exits 1 and names each problem with its location", () => {
  const spec = path.join(fixtures, "broken.openapi.yaml");
  const { code, stdout, stderr } = run(packageDir, "validate", spec);
  assert.equal(code, 1);
  assert.equal(stdout, "");
  assert.deepEqual(stderr.trim().split("\n"), [
    'error: duplicate operationId `listPets` (at paths["/owners"].get.operationId)',
    'error: unresolved $ref `#/components/schemas/Owner` (no components/schemas/Owner) (at paths["/owners"].get.responses["200"].content["application/json"].schema)',
    'note: the status 200 response type of operation `listPets` and the status 200 response type of operation `listPets` both name the identifier `ListPetsStatus200`; the latter is emitted as `ListPetsStatus200_2` (at paths["/owners"].get)',
    'note: the success response type of operation `listPets` and the success response type of operation `listPets` both name the identifier `ListPetsResponse`; the latter is emitted as `ListPetsResponse_2` (at paths["/owners"].get)',
    'note: the options type of operation `listPets` and the options type of operation `listPets` both name the identifier `ListPetsOptions`; the latter is emitted as `ListPetsOptions_2` (at paths["/owners"].get)',
    'note: the responses type of operation `listPets` and the responses type of operation `listPets` both name the identifier `ListPetsResponses`; the latter is emitted as `ListPetsResponses_2` (at paths["/owners"].get)',
    'note: the msw handler of operation `listPets` and the msw handler of operation `listPets` both name the identifier `listPetsHandler`; the latter is emitted as `listPets_2Handler` (at paths["/owners"].get)',
    'note: the client function of operation `listPets` and the client function of operation `listPets` both name the identifier `listPets`; the latter is emitted as `listPets_2` (at paths["/owners"].get)',
    'note: the reactQuery of operation `listPets` and the reactQuery of operation `listPets` both name the identifier `listPets`; the latter is emitted as `listPets_2` (at paths["/owners"].get)',
    `specmint: ${spec} has 2 problem(s)`,
  ]);
});

test("validate exits 0 on a valid spec without a config", () => {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-validate-")));
  const spec = path.join(fixtures, "tiny.openapi.yaml");
  const { code, stdout, stderr } = run(dir, "validate", spec);
  assert.deepEqual([code, stdout.trim(), stderr], [0, `specmint: ${spec} is valid`, ""]);
  assert.ok(!existsSync(path.join(dir, ".cache")), "without a config, validate caches outside the current folder");
});

test("validate with -l silent prints only the spec problems", () => {
  const valid = run(packageDir, "validate", path.join(fixtures, "tiny.openapi.yaml"), "-l", "silent");
  assert.deepEqual([valid.code, valid.stdout, valid.stderr], [0, "", ""]);

  const broken = run(packageDir, "validate", path.join(fixtures, "broken.openapi.yaml"), "-l", "silent");
  assert.equal(broken.code, 1);
  assert.equal(broken.stderr.trim().split("\n").length, 3);

  const loud = run(packageDir, "validate", path.join(fixtures, "tiny.openapi.yaml"), "-l", "loud");
  assert.equal(loud.code, 1);
  assert.match(loud.stderr, /unknown log level `loud`/);
});

const notes = [
  'note: unresolved $ref `#/components/x-docs/Pets` in extension `x-docs` (no components/x-docs/Pets) (at paths["/pets"].get["x-docs"])',
  "note: $ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)",
];

test("generate prints each note, and notes don't fail strict validation", () => {
  for (const validate of [true, "strict"]) {
    const dir = project({ adapter: { validate } });
    copyFileSync(path.join(fixtures, "notes.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
    const { code, stdout, stderr } = run(dir, "-c", "settings/specmint.config.json", "--plugins", "ts");
    assert.equal(code, 0, String(validate));
    assert.equal(stdout.trim(), path.join(dir, "settings", "gen", "types.ts"));
    assert.deepEqual(stderr.trim().split("\n"), notes);

    const silent = run(dir, "-c", "settings/specmint.config.json", "--plugins", "ts", "--force", "-l", "silent");
    assert.deepEqual([silent.code, silent.stderr], [0, ""]);
  }
});

test("validate prints notes and exits 0 when a spec has only notes", () => {
  const spec = path.join(fixtures, "notes.openapi.yaml");
  const loud = run(packageDir, "validate", spec);
  assert.deepEqual([loud.code, loud.stdout.trim(), loud.stderr.trim().split("\n")], [0, `specmint: ${spec} is valid`, notes]);

  const silent = run(packageDir, "validate", spec, "-l", "silent");
  assert.deepEqual([silent.code, silent.stdout, silent.stderr], [0, "", ""]);
});

test("validate refuses the flags only generate takes", () => {
  const { code, stderr } = run(packageDir, "validate", path.join(fixtures, "tiny.openapi.yaml"), "--force");
  assert.equal(code, 2);
  assert.match(stderr, /--force is not a validate option/);
});

test("validate without an input checks the config's input", () => {
  const dir = project();
  const elsewhere = path.join(dir, "elsewhere");
  const { code, stdout } = run(elsewhere, "validate", "-c", "../settings/specmint.config.json");
  assert.equal(code, 0);
  assert.equal(stdout.trim(), `specmint: ${path.join(dir, "settings", "spec.yaml")} is valid`);

  const nothing = run(elsewhere, "validate");
  assert.equal(nothing.code, 1);
  assert.match(nothing.stderr, /pass a spec to validate/);
});

for (const type of ["enum", "asConst"]) {
  test(`awkward schema and enum names still give types tsc --strict accepts, with ${type} enums`, () => {
    const dir = project({ output: { path: "gen", defaultBanner: false }, plugins: { ts: { enum: { type } } } });
    copyFileSync(path.join(fixtures, "awkward-names.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
    assert.equal(run(dir, "-c", "settings/specmint.config.json", "-l", "silent").code, 0);
    const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
    const types = path.join(dir, "settings", "gen", "types.ts");
    const result = spawnSync(tsc, ["--noEmit", "--strict", "--target", "es2023", "--types", "", types], {
      cwd: dir,
      encoding: "utf8",
      shell: process.platform === "win32",
    });
    assert.equal(result.status, 0, result.stdout);
  });
}

test("generate prints spec problems, then plugin warnings, then notes", () => {
  const dir = project({ plugins: { ts: true, zod: true } });
  copyFileSync(path.join(fixtures, "findings.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
  const { code, stderr } = run(dir, "-c", "settings/specmint.config.json", "--plugins", "zod");
  assert.equal(code, 0);
  assert.deepEqual(stderr.trim().split("\n"), [
    'warning: duplicate operationId `listPets` (at paths["/owners"].get.operationId)',
    "warning: zod.ts imports its cycle types from types.ts, which the `ts` plugin writes, but `ts` is not in this run. Generate types.ts too or the import will not resolve",
    "note: $ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)",
    'note: the status 200 response type of operation `listPets` and the status 200 response type of operation `listPets` both name the identifier `ListPetsStatus200`; the latter is emitted as `ListPetsStatus200_2` (at paths["/owners"].get)',
    'note: the success response type of operation `listPets` and the success response type of operation `listPets` both name the identifier `ListPetsResponse`; the latter is emitted as `ListPetsResponse_2` (at paths["/owners"].get)',
    'note: the options type of operation `listPets` and the options type of operation `listPets` both name the identifier `ListPetsOptions`; the latter is emitted as `ListPetsOptions_2` (at paths["/owners"].get)',
    'note: the responses type of operation `listPets` and the responses type of operation `listPets` both name the identifier `ListPetsResponses`; the latter is emitted as `ListPetsResponses_2` (at paths["/owners"].get)',
  ]);
});

const flagWarning =
  "warning: schema `Flag` has a boolean value, which a TypeScript `enum` member cannot hold, so types.ts writes it as an `as const` object";
const flagNote =
  "note: $ref `#/components/schemas/Flag` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Flag.example)";

function flagsProject(spec: string) {
  const dir = project({ plugins: { ts: { enum: { type: "enum" } } } });
  copyFileSync(path.join(fixtures, spec), path.join(dir, "settings", "spec.yaml"));
  return dir;
}

test("validate prints plugin warnings between spec problems and notes without changing the exit code", () => {
  const valid = run(flagsProject("flags.openapi.yaml"), "validate", "-c", "settings/specmint.config.json");
  assert.deepEqual([valid.code, valid.stderr.trim().split("\n")], [0, [flagWarning, flagNote]]);

  const silent = run(flagsProject("flags.openapi.yaml"), "validate", "-c", "settings/specmint.config.json", "-l", "silent");
  assert.deepEqual([silent.code, silent.stdout, silent.stderr], [0, "", ""]);

  const brokenDir = flagsProject("flags-broken.openapi.yaml");
  const broken = run(brokenDir, "validate", "-c", "settings/specmint.config.json");
  assert.equal(broken.code, 1);
  assert.deepEqual(broken.stderr.trim().split("\n"), [
    'error: duplicate operationId `listFlags` (at paths["/others"].get.operationId)',
    flagWarning,
    flagNote,
    'note: the status 200 response type of operation `listFlags` and the status 200 response type of operation `listFlags` both name the identifier `ListFlagsStatus200`; the latter is emitted as `ListFlagsStatus200_2` (at paths["/others"].get)',
    'note: the success response type of operation `listFlags` and the success response type of operation `listFlags` both name the identifier `ListFlagsResponse`; the latter is emitted as `ListFlagsResponse_2` (at paths["/others"].get)',
    'note: the options type of operation `listFlags` and the options type of operation `listFlags` both name the identifier `ListFlagsOptions`; the latter is emitted as `ListFlagsOptions_2` (at paths["/others"].get)',
    'note: the responses type of operation `listFlags` and the responses type of operation `listFlags` both name the identifier `ListFlagsResponses`; the latter is emitted as `ListFlagsResponses_2` (at paths["/others"].get)',
    `specmint: ${path.join(brokenDir, "settings", "spec.yaml")} has 1 problem(s)`,
  ]);
});

test("validate without a config has no plugin warnings", () => {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-validate-")));
  const { code, stderr } = run(dir, "validate", path.join(fixtures, "flags.openapi.yaml"));
  assert.deepEqual([code, stderr.trim()], [0, flagNote]);
});

test("validate and generate note schema names that collide", () => {
  const dir = project();
  copyFileSync(path.join(fixtures, "colliding-names.openapi.yaml"), path.join(dir, "settings", "spec.yaml"));
  const collision = 'schemas `Date` and `_Date` both name the identifier `_Date`; `_Date` is emitted as `_Date_2` (at components.schemas["_Date"])';

  const checked = run(dir, "validate", "-c", "settings/specmint.config.json");
  assert.deepEqual([checked.code, checked.stderr.trim()], [0, `note: ${collision}`]);

  const alone = run(dir, "validate", path.join(dir, "settings", "spec.yaml"));
  assert.equal(alone.code, 0);
  assert.equal(alone.stderr.trim().split("\n")[0], `note: ${collision}`);

  const generated = run(dir, "-c", "settings/specmint.config.json", "--force");
  assert.equal(generated.code, 0, generated.stderr);
  assert.equal(generated.stderr.trim(), `note: ${collision}`);
});
