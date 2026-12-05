import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

type Case = { plugins: Record<string, unknown>; error: string | null };

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cases = JSON.parse(readFileSync(path.join(packageDir, "test", "plugin-rules.json"), "utf8")) as Case[];
const tsc = path.join(packageDir, "node_modules", ".bin", "tsc");

function typeErrorsByCase(): { errors: string[][]; unexpected: string[] } {
  const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-rules-")));
  const files = cases.map(({ plugins }, index) => {
    const file = path.join(dir, `case-${index}.mts`);
    writeFileSync(
      file,
      [
        `import { defineConfig } from ${JSON.stringify(path.join(packageDir, "src", "config.mts"))};`,
        `defineConfig({ input: "spec.yaml", output: { path: "gen" }, plugins: ${JSON.stringify(plugins)} });`,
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

const { errors, unexpected } = typeErrorsByCase();

test("tsc reports nothing beyond the cases' own errors", () => {
  assert.deepEqual(unexpected, []);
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
