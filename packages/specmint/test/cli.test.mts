import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

function project() {
  const dir = mkdtempSync(path.join(tmpdir(), "specmint-cli-"));
  mkdirSync(path.join(dir, "configs"));
  mkdirSync(path.join(dir, "elsewhere"));
  const config = {
    input: path.join(fixtures, "tiny.openapi.yaml"),
    cache: { dir: path.join(dir, ".cache") },
    output: { path: path.join(dir, "gen") },
    plugins: { ts: true, faker: { seed: 2 }, msw: { parser: "faker" } },
  };
  writeFileSync(path.join(dir, "configs", "specmint.config.json"), JSON.stringify(config));
  return dir;
}

function run(cwd: string, ...args: string[]) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd, encoding: "utf8" });
  return { code: result.status, stdout: result.stdout, stderr: result.stderr };
}

test("--help lists every flag", () => {
  const { code, stdout } = run(packageDir, "--help");
  assert.equal(code, 0);
  for (const flag of ["--config", "--log-level", "--mode", "--plugins", "--force", "--timings", "--version", "--help", "input"]) {
    assert.match(stdout, new RegExp(flag), `${flag} missing from --help`);
  }
});

test("-c reads a config from another folder", () => {
  const dir = project();
  const { code, stdout } = run(path.join(dir, "elsewhere"), "-c", "../configs/specmint.config.json");
  assert.equal(code, 0);
  assert.deepEqual(
    stdout.trim().split("\n").map((file) => path.basename(file)),
    ["types.ts", "factories.ts", "handlers.ts"],
  );
});

test("an unchanged spec is skipped and --force writes it again", () => {
  const dir = project();
  const elsewhere = path.join(dir, "elsewhere");
  run(elsewhere, "-c", "../configs/specmint.config.json");

  const skipped = run(elsewhere, "-c", "../configs/specmint.config.json");
  assert.equal(skipped.stdout, "", "a skipped run writes nothing, so it lists no files");
  assert.match(skipped.stderr, /\(unchanged, skipped emit\)/);

  const forced = run(elsewhere, "-c", "../configs/specmint.config.json", "--force", "--timings");
  assert.equal(forced.stdout.trim().split("\n").length, 3);
  assert.match(forced.stderr, /^specmint: fetch=[\d.]+ms .* total=[\d.]+ms /);
});

test("the input argument replaces the config's input", () => {
  const dir = project();
  const parity = path.join(fixtures, "parity.openapi.yaml");
  const { code } = run(dir, "-c", "configs/specmint.config.json", parity, "--plugins", "ts");
  assert.equal(code, 0);
  const types = spawnSync("grep", ["-c", "GetNode", path.join(dir, "gen", "types.ts")], { encoding: "utf8" });
  assert.ok(Number(types.stdout) > 0, "types come from parity.openapi.yaml");
});

test("silent prints nothing and a bad flag value names the allowed ones", () => {
  const dir = project();
  const silent = run(dir, "-c", "configs/specmint.config.json", "-l", "silent");
  assert.deepEqual([silent.code, silent.stdout, silent.stderr], [0, "", ""]);

  const loud = run(dir, "-c", "configs/specmint.config.json", "-l", "loud");
  assert.equal(loud.code, 1);
  assert.match(loud.stderr, /unknown log level `loud` \(expected silent, info or debug\)/);

  const unknown = run(dir, "--bogus");
  assert.equal(unknown.code, 2);
  assert.match(unknown.stderr, /specmint --help/);
});
