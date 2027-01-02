import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-unused-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

const invalid = new Set(["broken.openapi.yaml"]);
const specs = readdirSync(fixtures).filter((file) => file.endsWith(".openapi.yaml") && !invalid.has(file));

const inline = {
  "helper-names": [
    "openapi: 3.0.3",
    "info: { title: t, version: '1' }",
    "paths: {}",
    "components:",
    "  schemas:",
    "    Kind: { type: string, enum: [DeepPartial, arrayOf, applyOverrides, withSyncedPagination] }",
    "",
  ].join("\n"),
  "no-schemas": "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\n",
};

const cases = [
  ...specs.map((spec) => ({
    label: spec.replace(/\.openapi\.yaml$/, ""),
    write: (target: string) => copyFileSync(path.join(fixtures, spec), target),
  })),
  ...Object.entries(inline).map(([label, source]) => ({
    label,
    write: (target: string) => writeFileSync(target, source),
  })),
];

for (const [{ label, write }, parser] of cases.flatMap((spec) => ["data", "faker"].map((parser) => [spec, parser] as const))) {
  const name = `${label}-${parser}`;
  const client = parser === "faker" ? { validator: "zod" } : true;
  const reactQuery =
    parser === "data"
      ? { hooks: true, suspense: true, returnType: "full", infinite: { queryParam: "limit" } }
      : { hooks: false, infinite: { queryParam: "limit" } };
  const { suspense: _suspense, ...vueOptions } = { suspense: false, ...reactQuery };
  const vueQuery = { ...vueOptions, output: { path: "vue-hooks", ...(label === "findings" && { banner: "// @ts-nocheck" }) } };
  test(`${name} with every plugin, msw parser ${parser}${parser === "faker" ? ", client validation" : ""}, React Query ${JSON.stringify(reactQuery)} and no banner passes tsc --strict --noUnusedLocals --noUnusedParameters`, () => {
    const project = path.join(dir, name);
    mkdirSync(project);
    write(path.join(project, "spec.yaml"));
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: true, faker: true, msw: { parser }, zod: true, client, reactQuery, vueQuery },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);

    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--noUnusedLocals",
        "--noUnusedParameters",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--lib", "es2023,dom",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        ...tsFiles(path.join(project, "gen")),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}
