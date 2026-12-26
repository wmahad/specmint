import assert from "node:assert/strict";
import { type ChildProcess, spawn } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

import { loadBinding } from "../src/binding.mts";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tinySpec = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "tiny.openapi.yaml");
const CONFIG = { input: "spec.yaml", cache: { dir: ".cache" }, output: { path: "gen" }, plugins: { ts: true } };

type Line = { out: string } | { err: string };

class Watch {
  readonly child: ChildProcess;
  readonly #lines: Line[] = [];
  #wake: (() => void) | undefined;

  constructor(cwd: string, args: string[] = []) {
    this.child = spawn("sh", ["-c", 'exec "$0" "$@" 2>&1', process.execPath, cli, "--watch", ...args], {
      cwd,
      stdio: ["ignore", "pipe", "inherit"],
    });
    createInterface({ input: this.child.stdout! }).on("line", (text) => {
      this.#lines.push(path.isAbsolute(text) ? { out: text } : { err: text });
      this.#wake?.();
    });
  }

  async until(wanted: (line: Line) => boolean): Promise<Line[]> {
    const deadline = Date.now() + 10_000;
    const seen: Line[] = [];
    while (Date.now() < deadline) {
      const line = this.#lines.shift();
      if (!line) {
        await Promise.race([new Promise<void>((resolve) => (this.#wake = resolve)), delay(100)]);
        continue;
      }
      seen.push(line);
      if (wanted(line)) return seen;
    }
    assert.fail(`timed out; saw ${JSON.stringify(seen, null, 2)}`);
  }

  async quiet(): Promise<void> {
    await delay(1_000);
    assert.deepEqual(this.#lines.splice(0), []);
  }

  async untilWatching(): Promise<Line[]> {
    return this.until((line) => "err" in line && line.err.startsWith("specmint: watching"));
  }

  async exited(): Promise<number | null> {
    if (this.child.exitCode !== null) return this.child.exitCode;
    const timer = setTimeout(() => this.child.kill("SIGKILL"), 10_000);
    const [code] = (await once(this.child, "exit")) as [number | null];
    clearTimeout(timer);
    return code;
  }

  stop(): void {
    this.child.kill();
  }
}

function project(config: string | object = CONFIG, name = "specmint.config.json") {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-watch-")));
  copyFileSync(tinySpec, path.join(dir, "spec.yaml"));
  writeFileSync(path.join(dir, name), typeof config === "string" ? config : JSON.stringify(config));
  return dir;
}

test("editing the spec regenerates, and a save with no real change writes nothing", async (t) => {
  const dir = project();
  const spec = path.join(dir, "spec.yaml");
  const types = path.join(dir, "gen", "types.ts");
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  assert.deepEqual(await watch.untilWatching(), [
    { out: types },
    { err: "specmint: watching specmint.config.json, spec.yaml" },
  ]);
  await watch.quiet();

  const edited = readFileSync(spec, "utf8").replaceAll("Pet", "Animal");
  writeFileSync(spec, edited);
  assert.deepEqual(await watch.until((line) => "out" in line), [
    { err: "specmint: spec.yaml changed" },
    { out: types },
  ]);
  assert.match(readFileSync(types, "utf8"), /Animal/);

  const written = statSync(types).mtimeMs;
  writeFileSync(spec, edited);
  await watch.quiet();
  writeFileSync(spec, `${edited}# a comment\n`);
  const seen = await watch.until((line) => "err" in line && line.err.includes("unchanged"));
  assert.deepEqual(seen[0], { err: "specmint: spec.yaml changed" });
  assert.ok(!seen.some((line) => "out" in line));
  assert.equal(statSync(types).mtimeMs, written);
});

test("a failed run prints the error and keeps watching", async (t) => {
  const dir = project();
  const config = path.join(dir, "specmint.config.json");
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  await watch.untilWatching();

  writeFileSync(config, "{ not json");
  const broken = await watch.untilWatching();
  assert.deepEqual(broken[0], { err: "specmint: specmint.config.json changed" });
  assert.match("err" in broken[1]! ? broken[1].err : "", /^error: /);
  assert.deepEqual(broken.at(-1), { err: "specmint: watching specmint.config.json" });

  writeFileSync(config, JSON.stringify({ ...CONFIG, cache: { dir: ".cache2" } }));
  assert.deepEqual(await watch.untilWatching(), [
    { err: "specmint: specmint.config.json changed" },
    { out: path.join(dir, "gen", "types.ts") },
    { err: "specmint: watching specmint.config.json, spec.yaml" },
  ]);
});

test("after a failed run, saving the same bytes runs again", async (t) => {
  const dir = project();
  const spec = path.join(dir, "spec.yaml");
  writeFileSync(path.join(dir, "gen"), "in the way");
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  const first = await watch.untilWatching();
  assert.match("err" in first[0]! ? first[0].err : "", /^error: /);
  await watch.quiet();

  rmSync(path.join(dir, "gen"));
  writeFileSync(spec, readFileSync(spec));

  assert.deepEqual(await watch.until((line) => "out" in line), [
    { err: "specmint: spec.yaml changed" },
    { out: path.join(dir, "gen", "types.ts") },
  ]);
});

test("a config saved while it is being imported is picked up", async (t) => {
  const source = (out: string) => `export default ${JSON.stringify({ ...CONFIG, output: { path: out } })};\n`;
  const dir = project(
    `import { writeFileSync } from "node:fs";\n` +
      `writeFileSync(new URL(import.meta.url.split("?")[0]), ${JSON.stringify(source("out"))});\n` +
      source("gen"),
    "specmint.config.mjs",
  );
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  await watch.until((line) => "out" in line && line.out === path.join(dir, "out", "types.ts"));
});

test("editing a TypeScript config imports it again", async (t) => {
  const source = (out: string) => `export default ${JSON.stringify({ ...CONFIG, output: { path: out } })};\n`;
  const dir = project(source("gen"), "specmint.config.mts");
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  assert.deepEqual((await watch.untilWatching()).at(-1), { err: "specmint: watching specmint.config.mts, spec.yaml" });

  writeFileSync(path.join(dir, "specmint.config.mts"), source("out"));
  assert.deepEqual(await watch.until((line) => "out" in line), [
    { err: "specmint: specmint.config.mts changed" },
    { out: path.join(dir, "out", "types.ts") },
  ]);
});

test("a remote input says only the config is watched", async (t) => {
  const dir = project({ ...CONFIG, input: "http://127.0.0.1:9/openapi.yaml" });
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  const seen = await watch.untilWatching();

  assert.ok(
    seen.some(
      (line) =>
        "err" in line &&
        line.err === "specmint: http://127.0.0.1:9/openapi.yaml is not a local file, so only the config is watched",
    ),
    JSON.stringify(seen),
  );
  assert.deepEqual(seen.at(-1), { err: "specmint: watching specmint.config.json" });
});

test("a TypeScript config says the files it imports are not watched", async (t) => {
  const dir = project(`export default ${JSON.stringify(CONFIG)};\n`, "specmint.config.mts");
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  const seen = await watch.untilWatching();

  assert.deepEqual(seen.slice(-2), [
    { err: "specmint: files imported by specmint.config.mts are not watched, so restart after editing one" },
    { err: "specmint: watching specmint.config.mts, spec.yaml" },
  ]);
});

test("a config that does not load at startup says the spec is not watched until it does", async (t) => {
  const dir = project("export default {;\n", "specmint.config.mts");
  const config = path.join(dir, "specmint.config.mts");
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  const first = await watch.untilWatching();
  assert.deepEqual(first.slice(-3), [
    { err: "specmint: the config can't be loaded, so the spec is not watched until it loads" },
    { err: "specmint: files imported by specmint.config.mts are not watched, so restart after editing one" },
    { err: "specmint: watching specmint.config.mts" },
  ]);

  writeFileSync(config, `export default ${JSON.stringify(CONFIG)};\n`);
  const fixed = await watch.untilWatching();
  assert.deepEqual(fixed.at(-1), { err: "specmint: watching specmint.config.mts, spec.yaml" });
  assert.ok(fixed.some((line) => "out" in line));
});

test("Ctrl+C stops watching with exit code 0", { skip: process.platform === "win32" }, async (t) => {
  const dir = project();
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  await watch.untilWatching();

  watch.child.kill("SIGINT");

  assert.equal(await watch.exited(), 0);
});

test("a rerun prints spec problems, then plugin warnings, then notes", async (t) => {
  const dir = project({ ...CONFIG, plugins: { ts: true, zod: true } });
  const watch = new Watch(dir, ["--plugins", "zod"]);
  t.after(() => watch.stop());
  await watch.untilWatching();

  copyFileSync(
    path.join(path.dirname(tinySpec), "findings.openapi.yaml"),
    path.join(dir, "spec.yaml"),
  );
  assert.deepEqual(await watch.until((line) => "out" in line), [
    { err: "specmint: spec.yaml changed" },
    { err: 'warning: duplicate operationId `listPets` (at paths["/owners"].get.operationId)' },
    {
      err: "warning: zod.ts imports its cycle types from types.ts, which the `ts` plugin writes, but `ts` is not in this run. Generate types.ts too or the import will not resolve",
    },
    {
      err: "note: $ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)",
    },
    { err: 'note: the status 200 response type of operation `listPets` and the status 200 response type of operation `listPets` both name the identifier `ListPetsStatus200`; the latter is emitted as `ListPetsStatus200_2` (at paths["/owners"].get)' },
    { err: 'note: the success response type of operation `listPets` and the success response type of operation `listPets` both name the identifier `ListPetsResponse`; the latter is emitted as `ListPetsResponse_2` (at paths["/owners"].get)' },
    { err: 'note: the options type of operation `listPets` and the options type of operation `listPets` both name the identifier `ListPetsOptions`; the latter is emitted as `ListPetsOptions_2` (at paths["/owners"].get)' },
    { err: 'note: the responses type of operation `listPets` and the responses type of operation `listPets` both name the identifier `ListPetsResponses`; the latter is emitted as `ListPetsResponses_2` (at paths["/owners"].get)' },
    { out: path.join(dir, "gen", "zod.ts") },
  ]);
});

test("a function config receives watch: true", async (t) => {
  const dir = project(
    [
      'import { writeFileSync } from "node:fs";',
      "export default (cli) => {",
      '  writeFileSync(new URL("./cli.json", import.meta.url), JSON.stringify(cli));',
      '  return { input: "spec.yaml", cache: { dir: ".cache" }, output: { path: "gen" }, plugins: { ts: true } };',
      "};",
    ].join("\n"),
    "specmint.config.mjs",
  );
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  await watch.untilWatching();
  assert.deepEqual(JSON.parse(readFileSync(path.join(dir, "cli.json"), "utf8")), {
    watch: true,
    logLevel: "info",
    force: false,
  });
});

test("with an array config, editing one spec regenerates only that config", async (t) => {
  const dir = project([
    { name: "pets", input: "spec.yaml", cache: { dir: ".cache" }, output: { path: "gen/pets" }, plugins: { ts: true } },
    { name: "other", input: "other.yaml", cache: { dir: ".cache" }, output: { path: "gen/other" }, plugins: { ts: true } },
  ]);
  copyFileSync(tinySpec, path.join(dir, "other.yaml"));
  const watch = new Watch(dir);
  t.after(() => watch.stop());

  assert.deepEqual(await watch.untilWatching(), [
    { err: "specmint: generating pets" },
    { out: path.join(dir, "gen", "pets", "types.ts") },
    { err: "specmint: generating other" },
    { out: path.join(dir, "gen", "other", "types.ts") },
    { err: "specmint: watching specmint.config.json, spec.yaml, other.yaml" },
  ]);
  await watch.quiet();

  writeFileSync(path.join(dir, "other.yaml"), readFileSync(tinySpec, "utf8").replaceAll("Pet", "Animal"));
  assert.deepEqual(await watch.until((line) => "out" in line), [
    { err: "specmint: other.yaml changed" },
    { err: "specmint: generating other" },
    { out: path.join(dir, "gen", "other", "types.ts") },
  ]);
  await watch.quiet();
});

test("the affected configs come from the targets as they were before the run, as in the Rust CLI", () => {
  const dir = project([{ name: "pets", ...CONFIG }]);
  copyFileSync(tinySpec, path.join(dir, "other.yaml"));
  const binding = loadBinding();
  const source = { configPath: path.join(dir, "specmint.config.json") };
  const targets = binding.watchTargets(source);
  writeFileSync(source.configPath, JSON.stringify([{ name: "pets", ...CONFIG, input: "other.yaml" }]));

  assert.deepEqual(binding.watchAffected(targets, [path.join(dir, "spec.yaml")]), [0]);
  assert.deepEqual(binding.watchAffected(targets, [path.join(dir, "other.yaml")]), []);
  assert.equal(binding.watchAffected(targets, [source.configPath]), null);
});

test("a failed config is retried by the same bytes after another config succeeds", async (t) => {
  const dir = project([
    { name: "pets", input: "spec.yaml", cache: { dir: ".cache" }, output: { path: "gen/pets" }, plugins: { ts: true } },
    { name: "other", input: "other.yaml", cache: { dir: ".cache" }, output: { path: "gen/other" }, plugins: { ts: true } },
  ]);
  writeFileSync(path.join(dir, "spec.yaml"), "openapi: [");
  copyFileSync(tinySpec, path.join(dir, "other.yaml"));
  const watch = new Watch(dir);
  t.after(() => watch.stop());
  await watch.untilWatching();
  await watch.quiet();

  writeFileSync(path.join(dir, "other.yaml"), readFileSync(tinySpec, "utf8").replaceAll("Pet", "Animal"));
  await watch.until((line) => "out" in line);
  await watch.quiet();

  writeFileSync(path.join(dir, "spec.yaml"), "openapi: [");
  const seen = await watch.until((line) => "err" in line && line.err.startsWith("error: pets: "));
  assert.deepEqual(seen.slice(0, 2), [{ err: "specmint: spec.yaml changed" }, { err: "specmint: generating pets" }]);
});
