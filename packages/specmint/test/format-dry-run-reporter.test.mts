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

const TOOLS = ["prettier", "biome", "oxfmt", "oxlint", "eslint"];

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

type Run = { errors: string[]; configs: Record<string, unknown>[] } & Record<string, unknown>;

function singleConfig<T>(stdout: string): T {
  assert.equal(stdout.trim().split("\n").length, 1);
  const run = JSON.parse(stdout) as Run;
  assert.ok(validateReport(run), JSON.stringify(validateReport.errors));
  assert.ok(run.configs.length <= 1);
  return { ...run, error: run.errors[0], ...run.configs[0] } as T;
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
  assert.equal(
    stderr,
    `specmint: output.postGenerate failed (\`${command}\`)\nspecmint: output.postGenerate: \`${command}\` exited with code 2:\nchecking\ntypecheck failed\n`,
  );

  const json = run(dir, "--reporter", "json");
  assert.equal(json.code, 1);
  const report = singleConfig<{ status: string; error: string }>(json.stdout);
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
  const report = singleConfig<{ files: { path: string; status: string }[]; dryRun: boolean }>(json.stdout);
  assert.equal(report.dryRun, true);
  assert.deepEqual(
    report.files.map((file) => [file.path, file.status]),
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
  const report = singleConfig<{ files: { status: string }[] }>(run(dir, "--dry-run", "--force", "--reporter", "json").stdout);
  assert.deepEqual(
    report.files.map((file) => file.status),
    ["unchanged", "unchanged"],
  );
});

test("--reporter json prints one report that matches the checked-in schema, with problems, warnings, notes and passes", () => {
  const dir = project({ format: "auto", lint: "oxlint" });
  copyFileSync(path.join(fixtures, "findings.openapi.yaml"), path.join(dir, "spec.yaml"));
  const { code, stdout, stderr } = run(dir, "--reporter", "json");
  assert.equal(code, 0, stderr);
  assert.equal(stdout.trim().split("\n").length, 1);
  const report = singleConfig<{
    version: number;
    status: string;
    problems: unknown[];
    warnings: string[];
    notes: unknown[];
    passes: { kind: string; name: string; status: string }[];
  }>(stdout);
  assert.equal(report.version, 1);
  assert.equal(report.status, "ok");
  assert.ok(report.problems.length > 0, "findings.openapi.yaml has spec problems");
  assert.ok(report.notes.length > 0, "findings.openapi.yaml has notes");
  assert.ok(report.warnings.some((warning) => warning.startsWith('output.format is "auto"')));
  assert.deepEqual(
    report.passes.map((pass) => [pass.kind, pass.name, pass.status]),
    [
      ["format", "auto", "skipped"],
      ["lint", "oxlint", "ran"],
    ],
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

test("a gitignored output folder is still formatted", () => {
  for (const { name, files } of formatters) {
    const dir = project({ format: name }, { ...files, ".gitignore": "gen/\n" });
    spawnSync("git", ["init", "-q"], { cwd: dir });
    const { code, stderr } = run(dir);
    assert.equal(code, 0, stderr);
    assert.doesNotMatch(stderr, /^warning:/m);
    assert.equal(statementEnds(types(dir)), 0, `${name} formatted the gitignored output`);
  }
});

test("a formatter that ignores the output folder is warned about instead of reported as formatting it", () => {
  const ignores: [string, Record<string, string>][] = [
    ["prettier", { ".prettierignore": "gen\n" }],
    ["oxfmt", { ".oxfmtrc.json": JSON.stringify({ ignorePatterns: ["gen/**"] }) }],
    ["biome", { "biome.json": JSON.stringify({ files: { includes: ["**", "!gen"] } }) }],
  ];
  for (const [name, files] of ignores) {
    const dir = project({ format: name }, files);
    const { code, stderr } = run(dir);
    assert.equal(code, 0, stderr);
    assert.match(stderr, new RegExp(`^warning: output\\.format: ${name} skipped 2 of 2 generated files`, "m"));
    assert.match(stderr, new RegExp(`^specmint: ${name} ran but skipped every generated file$`, "m"));
    assert.doesNotMatch(stderr, /formatted with/);
  }
});

test("a failed output pass keeps the files, findings and passes gathered before it, in text and json", () => {
  const dir = project({ format: "auto", postGenerate: ["node -e \"process.exit(3)\""] });
  copyFileSync(path.join(fixtures, "findings.openapi.yaml"), path.join(dir, "spec.yaml"));

  const text = run(dir);
  assert.equal(text.code, 1);
  assert.match(text.stdout, /types\.ts/);
  assert.match(text.stderr, /^warning: output\.format is "auto"/m);
  assert.match(text.stderr, /^note: /m);
  assert.match(text.stderr, /^specmint: output\.postGenerate failed/m);
  assert.match(text.stderr, /exited with code 3/);

  const json = run(dir, "--reporter", "json");
  assert.equal(json.code, 1);
  assert.equal(json.stdout.trim().split("\n").length, 1);
  const report = singleConfig<{
    status: string;
    error: string;
    files: unknown[];
    problems: unknown[];
    warnings: string[];
    notes: unknown[];
    passes: { status: string }[];
  }>(json.stdout);
  assert.equal(report.status, "error");
  assert.match(report.error, /exited with code 3/);
  for (const list of [report.files, report.problems, report.warnings, report.notes]) assert.ok(list.length > 0);
  assert.deepEqual(
    report.passes.map((pass) => pass.status),
    ["skipped", "failed"],
  );
});

test("--reporter json prints an error report when there is no config", () => {
  const empty = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-format-")));
  for (const args of [[], ["-c", "missing.json"]]) {
    const { code, stdout } = run(empty, "--reporter", "json", ...args);
    assert.equal(code, 1);
    const report = singleConfig<{ status: string; error: string }>(stdout);
    assert.equal(report.status, "error");
    assert.match(report.error, args.length ? /does not exist/ : /^no specmint\.config/);
  }
});

test("report paths are relative to the config's folder, whichever way the config is named", () => {
  const dir = project();
  const elsewhere = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-format-")));
  for (const [cwd, flag] of [
    [dir, "./specmint.config.json"],
    [elsewhere, path.join(dir, "specmint.config.json")],
  ]) {
    const report = singleConfig<{ files: { path: string }[] }>(run(cwd, "-c", flag, "--force", "--reporter", "json").stdout);
    assert.deepEqual(
      report.files.map((file) => file.path),
      ["gen/types.ts", "gen/factories.ts"],
    );
  }
});

test("the report schema is exported and published", () => {
  assert.equal(
    require.resolve("specmint/report.schema.json"),
    path.join(packageDir, "src", "generated", "report.schema.json"),
  );
  const packed = spawnSync("npm", ["pack", "--dry-run", "--json", "--ignore-scripts"], {
    cwd: packageDir,
    encoding: "utf8",
    shell: process.platform === "win32",
  });
  assert.equal(packed.status, 0, packed.stderr);
  const [{ files }] = JSON.parse(packed.stdout) as [{ files: { path: string }[] }];
  assert.ok(files.some((file) => file.path === "src/generated/report.schema.json"));
});

const eslintConfig = (ignores: string[]) => `
const parser = {
  parse: (code) => ({ type: "Program", body: [], comments: [], tokens: [], range: [0, code.length], loc: { start: { line: 1, column: 0 }, end: { line: 1, column: 0 } } }),
};
const local = { rules: { note: { create: (context) => ({ Program: (node) => context.report({ node, message: "generated file seen" }) }) } } };
export default [
  { ignores: ${JSON.stringify(ignores)} },
  { files: ["**/*.ts"], languageOptions: { parser }, plugins: { local }, rules: { "local/note": "warn" } },
];
`;

type LintReport = { warnings: string[]; passes: { status: string; output: string | null }[] };

test("eslint's warnings on a successful run reach the text and json reports", () => {
  const dir = project({ lint: "eslint" }, { "eslint.config.mjs": eslintConfig([]) });
  const text = run(dir);
  assert.equal(text.code, 0, text.stderr);
  assert.match(text.stderr, /^specmint: linted with eslint$/m);
  assert.match(text.stderr, /generated file seen/);
  assert.doesNotMatch(text.stderr, /^warning:/m);

  const report = singleConfig<LintReport>(run(dir, "--force", "--reporter", "json").stdout);
  assert.match(report.passes[0].output ?? "", /generated file seen/);
});

test("generated files eslint ignores are warned about and the run is not recorded as done", () => {
  for (const [ignores, skipped, status] of [
    [["gen/types.ts"], ["gen/types.ts"], "ran"],
    [["gen/**"], ["gen/types.ts", "gen/factories.ts"], "ignored"],
  ] as const) {
    const dir = project({ lint: "eslint" }, { "eslint.config.mjs": eslintConfig([...ignores]) });
    for (let attempt = 0; attempt < 2; attempt++) {
      const { code, stdout, stderr } = run(dir, "--reporter", "json");
      assert.equal(code, 0, stderr);
      const report = singleConfig<LintReport & { skipped: boolean }>(stdout);
      assert.equal(report.skipped, false);
      assert.equal(report.passes[0].status, status);
      assert.deepEqual(report.warnings, [
        `output.lint: eslint skipped ${skipped.length} of 2 generated files, which are left as written (check its ignore settings): ${skipped.join(", ")}`,
      ]);
    }
  }
});

function arrayProject(output: Record<string, unknown> = {}) {
  const dir = project();
  const configs = ["pets", "store"].map((name) => ({
    name,
    input: "spec.yaml",
    cache: { dir: ".cache" },
    output: { path: `gen/${name}`, clean: true, ...output },
    plugins: { ts: true },
  }));
  writeFileSync(path.join(dir, "specmint.config.json"), JSON.stringify(configs));
  return dir;
}

test("--reporter json prints one report listing every config of an array, also under --dry-run", () => {
  const dir = arrayProject({ format: "prettier" });
  for (const flags of [["--dry-run"], []]) {
    const { code, stdout, stderr } = run(dir, "--reporter", "json", ...flags);
    assert.equal(code, 0, stderr);
    assert.equal(stdout.trim().split("\n").length, 1);
    const report = JSON.parse(stdout) as {
      dryRun: boolean;
      configs: { name: string; files: { path: string }[]; passes: { status: string }[] }[];
    };
    assert.ok(validateReport(report), JSON.stringify(validateReport.errors));
    assert.equal(report.dryRun, flags.length > 0);
    assert.deepEqual(
      report.configs.map((config) => [config.name, config.files.map((file) => file.path), config.passes.map((pass) => pass.status)]),
      ["pets", "store"].map((name) => [name, [`gen/${name}/types.ts`], [flags.length > 0 ? "skipped" : "ran"]]),
    );
  }
});

test("a failing config of an array keeps the other configs in the one report", () => {
  const dir = arrayProject({ postGenerate: ["test -d gen/store"] });
  const { code, stdout } = run(dir, "--reporter", "json");
  assert.equal(code, 1);
  const report = JSON.parse(stdout) as { status: string; errors: string[]; configs: { name: string; error: string | null; files: unknown[] }[] };
  assert.ok(validateReport(report), JSON.stringify(validateReport.errors));
  assert.equal(report.status, "error");
  assert.equal(report.errors.length, 1);
  assert.match(report.errors[0], /^pets: output\.postGenerate: /);
  assert.deepEqual(
    report.configs.map((config) => [config.name, config.error, config.files.length]),
    [
      ["pets", report.errors[0], 1],
      ["store", null, 1],
    ],
  );
});

test("createSpecmint keeps the files and warnings of a config whose output pass failed", async () => {
  const dir = project();
  const { createSpecmint } = (await import("specmint")) as typeof import("../src/index.mts");
  const result = await createSpecmint(
    { input: "spec.yaml", output: { path: "gen", format: "auto", postGenerate: ["exit 3"] }, plugins: { ts: true } },
    { root: dir },
  ).safeBuild();
  assert.equal(result.errors.length, 1);
  assert.match(result.errors[0], /^output\.postGenerate: `exit 3` exited with code 3/);
  assert.deepEqual(result.files, [path.join(dir, "gen", "types.ts")]);
  assert.equal(result.warnings.length, 1);
  assert.equal(result.configs[0].error, result.errors[0]);
});

test("barrel files are formatted with the other output and listed by --dry-run and the json report", () => {
  const dir = project({ format: "prettier", barrel: { type: "named" } }, { ".prettierrc": JSON.stringify({ semi: false }), ".gitignore": "gen/\n" });
  const listed = (flags: string[]) =>
    singleConfig<{ files: { path: string; status: string }[] }>(run(dir, "--reporter", "json", ...flags).stdout)
      .files.map((file) => `${file.status} ${file.path}`)
      .sort();
  const files = ["gen/factories.ts", "gen/index.ts", "gen/types.ts"];
  assert.deepEqual(listed(["--dry-run"]), files.map((file) => `created ${file}`));
  assert.deepEqual(listed([]), files.map((file) => `created ${file}`));
  const barrel = readFileSync(path.join(dir, "gen", "index.ts"), "utf8");
  assert.match(barrel, /^export /m);
  assert.doesNotMatch(barrel, /;$/m);
  assert.deepEqual(listed([]), files.map((file) => `unchanged ${file}`));
  assert.deepEqual(listed(["--dry-run", "--force"]), files.map((file) => `unchanged ${file}`));
});
