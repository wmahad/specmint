import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const Ajv2020 = require("ajv/dist/2020").default as new (options: object) => {
  compile(schema: object): ((data: unknown) => boolean) & { errors?: unknown };
};

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const bins = path.join(packageDir, "node_modules", ".bin");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");
const reportSchema = JSON.parse(readFileSync(path.join(packageDir, "src", "generated", "report.schema.json"), "utf8")) as object;
const validateReport = new Ajv2020({ strict: true, allErrors: true }).compile(reportSchema);

const TOOLS = ["prettier", "biome", "oxfmt", "oxlint"];

function project(output: Record<string, unknown> = {}, files: Record<string, string> = {}) {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-format-")));
  copyFileSync(path.join(fixtures, "tiny.openapi.yaml"), path.join(dir, "spec.yaml"));
  mkdirSync(path.join(dir, "node_modules", ".bin"), { recursive: true });
  for (const tool of TOOLS) symlinkSync(path.join(bins, tool), path.join(dir, "node_modules", ".bin", tool));
  writeConfig(dir, output);
  for (const [name, contents] of Object.entries(files)) writeFileSync(path.join(dir, name), contents);
  return dir;
}

function writeConfig(dir: string, output: Record<string, unknown>) {
  const config = {
    input: "spec.yaml",
    cache: { dir: ".cache" },
    output: { path: "gen", clean: true, ...output },
    plugins: { ts: true, faker: { seed: 2 } },
  };
  writeFileSync(path.join(dir, "specmint.config.json"), JSON.stringify(config));
}

function run(cwd: string, ...args: string[]) {
  const result = spawnSync(process.execPath, [cli, ...args], { cwd, encoding: "utf8" });
  return { code: result.status, stdout: result.stdout, stderr: result.stderr };
}

function tool(cwd: string, name: string, ...args: string[]) {
  return spawnSync(path.join(bins, name), args, { cwd, encoding: "utf8" });
}

function snapshot(dir: string): Record<string, string> {
  const files: Record<string, string> = {};
  const walk = (current: string) => {
    for (const name of readdirSync(current)) {
      const full = path.join(current, name);
      if (name === "node_modules") continue;
      if (statSync(full).isDirectory()) walk(full);
      else files[path.relative(dir, full)] = readFileSync(full, "utf8");
    }
  };
  walk(dir);
  return files;
}

function types(dir: string) {
  return readFileSync(path.join(dir, "gen", "types.ts"), "utf8");
}

function statementEnds(text: string) {
  return text.split("\n").filter((line) => /^export (type|interface|const|enum|function)/.test(line) && line.trimEnd().endsWith(";")).length;
}

const formatters: { name: string; files: Record<string, string>; check: string[] }[] = [
  { name: "prettier", files: { ".prettierrc": JSON.stringify({ semi: false }) }, check: ["--check", "gen"] },
  {
    name: "biome",
    files: { "biome.json": JSON.stringify({ javascript: { formatter: { semicolons: "asNeeded" } } }) },
    check: ["format", "gen"],
  },
  { name: "oxfmt", files: { ".oxfmtrc.json": JSON.stringify({ semi: false }) }, check: ["--check", "gen"] },
];

const unformatted = (() => {
  const dir = project();
  assert.equal(run(dir).code, 0);
  return types(dir);
})();

for (const { name, files, check } of formatters) {
  test(`output.format "${name}" formats the generated files with ${name} and its config`, () => {
    assert.ok(statementEnds(unformatted) > 0, "unformatted output ends statements with semicolons");
    const dir = project({ format: name }, files);
    const { code, stderr } = run(dir);
    assert.equal(code, 0, stderr);
    assert.match(stderr, new RegExp(`^specmint: formatted with ${name}$`, "m"));
    assert.notEqual(types(dir), unformatted);
    assert.equal(statementEnds(types(dir)), 0, `${name} applied semicolons-as-needed from its config`);
    const checked = tool(dir, name, ...check);
    assert.equal(checked.status, 0, `${name} accepts the output as formatted:\n${checked.stdout}${checked.stderr}`);
  });

  test(`output.format "auto" detects ${name} from its config file`, () => {
    const dir = project({ format: "auto" }, files);
    const { code, stderr } = run(dir);
    assert.equal(code, 0, stderr);
    assert.match(stderr, new RegExp(`^specmint: formatted with ${name} \\(auto\\)$`, "m"));
    assert.equal(statementEnds(types(dir)), 0);
  });
}

test('output.format "auto" detects a formatter from package.json devDependencies, in the documented order', () => {
  const dir = project(
    { format: "auto" },
    { "package.json": JSON.stringify({ devDependencies: { prettier: "3.0.0", "@biomejs/biome": "2.0.0" } }) },
  );
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.match(stderr, /^specmint: formatted with biome \(auto\)$/m);
});

test('output.format "auto" warns and leaves the files alone when the project uses no formatter', () => {
  const dir = project({ format: "auto" });
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.match(stderr, /^warning: output\.format is "auto" but the project uses none of oxfmt, biome, prettier/m);
  assert.equal(types(dir), unformatted);
});

test('output.lint "auto" runs oxlint from its config file on the generated files', () => {
  const dir = project({ lint: "auto" }, { ".oxlintrc.json": "{}" });
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.match(stderr, /^specmint: linted with oxlint \(auto\)$/m);
});

test("output.postGenerate runs each command from the project root after the files are written", () => {
  const dir = project({
    postGenerate: [
      `node -e "require('fs').writeFileSync('done.txt', String(require('fs').existsSync('gen/types.ts')))"`,
      { name: "second", command: "node -e \"require('fs').appendFileSync('done.txt', ' second')\"" },
    ],
  });
  const { code, stderr } = run(dir);
  assert.equal(code, 0, stderr);
  assert.equal(readFileSync(path.join(dir, "done.txt"), "utf8"), "true second");
  assert.match(stderr, /^specmint: ran second$/m);
});

test("a failing output.postGenerate command fails the run with its output", () => {
  const command = `node -e "console.log('checking'); console.error('typecheck failed'); process.exit(2)"`;
  const dir = project({ postGenerate: [command] });
  const { code, stderr } = run(dir);
  assert.equal(code, 1);
  assert.equal(stderr, `specmint: output.postGenerate: \`${command}\` exited with code 2:\nchecking\ntypecheck failed\n`);

  const json = run(dir, "--reporter", "json");
  assert.equal(json.code, 1);
  const report = JSON.parse(json.stdout) as { status: string; error: string };
  assert.ok(validateReport(report), JSON.stringify(validateReport.errors));
  assert.equal(report.status, "error");
  assert.match(report.error, /typecheck failed/);
});

test("--dry-run on a fresh folder lists every file as created and writes nothing", () => {
  const dir = project({ format: "prettier", postGenerate: ["node -e \"require('fs').writeFileSync('ran.txt', '')\""] });
  const before = snapshot(dir);
  const { code, stdout, stderr } = run(dir, "--dry-run");
  assert.equal(code, 0, stderr);
  assert.deepEqual(snapshot(dir), before);
  assert.equal(stdout, `created ${path.join(dir, "gen", "types.ts")}\ncreated ${path.join(dir, "gen", "factories.ts")}\n`);
  assert.equal(
    stderr,
    [
      "specmint: dry run, output.format not run",
      `specmint: dry run, output.postGenerate not run (\`node -e "require('fs').writeFileSync('ran.txt', '')"\`)`,
      "specmint: dry run, 2 created, 0 changed, 0 removed, 0 unchanged; nothing was written",
      "",
    ].join("\n"),
  );
});

test("--dry-run on an existing folder lists changed and removed files and writes nothing", () => {
  const dir = project();
  assert.equal(run(dir).code, 0);
  writeFileSync(path.join(dir, "gen", "stale.ts"), "export {};\n");
  writeFileSync(path.join(dir, "gen", "types.ts"), `${types(dir)}// edited\n`);
  const before = snapshot(dir);

  const { code, stdout } = run(dir, "--dry-run");
  assert.equal(code, 0);
  assert.deepEqual(snapshot(dir), before);
  assert.equal(stdout, `changed ${path.join(dir, "gen", "types.ts")}\nremoved ${path.join(dir, "gen", "stale.ts")}\n`);

  const json = run(dir, "--dry-run", "--reporter", "json");
  const report = JSON.parse(json.stdout) as { files: { path: string; status: string }[]; dryRun: boolean };
  assert.ok(validateReport(report), JSON.stringify(validateReport.errors));
  assert.equal(report.dryRun, true);
  assert.deepEqual(
    report.files.map((file) => [path.relative(dir, file.path), file.status]),
    [
      ["gen/types.ts", "changed"],
      ["gen/factories.ts", "unchanged"],
      ["gen/stale.ts", "removed"],
    ],
  );
  assert.deepEqual(snapshot(dir), before);
});

test("--dry-run after formatting sees the formatted files as unchanged", () => {
  const dir = project({ format: "prettier" });
  assert.equal(run(dir).code, 0);
  const report = JSON.parse(run(dir, "--dry-run", "--force", "--reporter", "json").stdout) as { files: { status: string }[] };
  assert.deepEqual(
    report.files.map((file) => file.status),
    ["unchanged", "unchanged"],
  );
});

test("--reporter json prints one report that matches the checked-in schema, with problems, warnings, notes and steps", () => {
  const dir = project({ format: "auto", lint: "oxlint" });
  copyFileSync(path.join(fixtures, "findings.openapi.yaml"), path.join(dir, "spec.yaml"));
  const { code, stdout, stderr } = run(dir, "--reporter", "json");
  assert.equal(code, 0, stderr);
  assert.equal(stdout.trim().split("\n").length, 1);
  const report = JSON.parse(stdout) as {
    version: number;
    status: string;
    problems: unknown[];
    warnings: string[];
    notes: unknown[];
    steps: { kind: string; name: string; status: string }[];
  };
  assert.ok(validateReport(report), JSON.stringify(validateReport.errors));
  assert.equal(report.version, 1);
  assert.equal(report.status, "ok");
  assert.ok(report.problems.length > 0, "findings.openapi.yaml has spec problems");
  assert.ok(report.notes.length > 0, "findings.openapi.yaml has notes");
  assert.ok(report.warnings.some((warning) => warning.startsWith('output.format is "auto"')));
  assert.deepEqual(
    report.steps.map((step) => [step.kind, step.name, step.status]),
    [["lint", "oxlint", "ran"]],
  );
});

test("an unknown --reporter names the allowed ones, and validate refuses the generate-only flags", () => {
  const dir = project();
  const bad = run(dir, "--reporter", "xml");
  assert.equal(bad.code, 2);
  assert.match(bad.stderr, /unknown reporter `xml` \(expected text or json\)/);
  for (const flag of ["--dry-run", "--reporter=json"]) {
    const refused = run(dir, "validate", flag);
    assert.equal(refused.code, 2);
  }
  assert.ok(!existsSync(path.join(dir, "gen")));
});
