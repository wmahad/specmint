import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

type Case = { plugins: Record<string, unknown>; error: string | null };

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cases = JSON.parse(readFileSync(path.join(packageDir, "test", "plugin-dependencies.json"), "utf8")) as Case[];
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const typos = [
  { input: "spec.yaml", output: { path: "gen" }, plugins: { ts: true, mws: true } },
  { input: "spec.yaml", output: { path: "gen" }, typo: 1 },
];

function typeErrorsByCase(): { errors: string[][]; unexpected: string[] } {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-dependencies-")));
  after(() => rmSync(dir, { recursive: true, force: true }));
  const configs = [
    ...cases.map(({ plugins }) => ({ input: "spec.yaml", output: { path: "gen" }, plugins })),
    ...typos,
  ];
  const files = configs.map((config, index) => {
    const file = path.join(dir, `case-${index}.mts`);
    writeFileSync(
      file,
      [
        `import { defineConfig } from ${JSON.stringify(path.join(packageDir, "src", "config.mts"))};`,
        `defineConfig(${JSON.stringify(config)});`,
      ].join("\n"),
    );
    return file;
  });
  const result = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--module", "nodenext",
      "--moduleResolution", "nodenext",
      "--target", "es2023",
      "--allowImportingTsExtensions",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      "--noErrorTruncation",
      ...files,
    ],
    { cwd: dir, encoding: "utf8" },
  );
  const errors: string[][] = files.map(() => []);
  const unexpected: string[] = [];
  for (const block of result.stdout.split(/\n(?=\S)/).filter(Boolean)) {
    const index = files.findIndex((file) => block.startsWith(`${path.basename(file)}(`));
    if (index >= 0) errors[index].push(block);
    else unexpected.push(block);
  }
  return { errors, unexpected: [...unexpected, result.stderr].filter(Boolean) };
}

let errors: string[][] = [];
let unexpected: string[] = [];

before(() => {
  ({ errors, unexpected } = typeErrorsByCase());
});

test("tsc reports nothing beyond the cases' own errors", () => {
  assert.deepEqual(unexpected, []);
});

typos.forEach((config, index) => {
  test(`an unknown key in ${JSON.stringify(config)} is a type error`, () => {
    const found = errors[cases.length + index];
    assert.equal(found.length, 1, found.join("\n---\n"));
    assert.match(found[0], /is not assignable to type 'never'/);
  });
});

cases.forEach(({ plugins, error }, index) => {
  test(`plugins ${JSON.stringify(plugins)} → ${error ?? "no error"} in TypeScript`, () => {
    if (error === null) {
      assert.deepEqual(errors[index], []);
    } else {
      assert.equal(errors[index].length, 1, errors[index].join("\n---\n"));
      assert.ok(errors[index][0].includes(JSON.stringify(error)), errors[index][0]);
    }
  });
});
