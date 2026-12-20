import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { parseTriple } from "@napi-rs/cli";

import { SUPPORTED_TARGETS, platformPackageName } from "../src/platform.mts";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const manifest = JSON.parse(readFileSync(path.join(packageDir, "package.json"), "utf8")) as {
  napi: { packageName: string; targets: string[] };
};
const workflow = readFileSync(path.join(packageDir, "..", "..", ".github", "workflows", "release.yml"), "utf8");
const napi = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "napi.cmd" : "napi");

function job(name: string): string {
  const start = workflow.indexOf(`\n  ${name}:\n`);
  assert.notEqual(start, -1, `release.yml has no ${name} job`);
  const rest = workflow.slice(start + 1);
  const end = rest.slice(1).search(/\n {2}[a-z-]+:\n/);
  return end === -1 ? rest : rest.slice(0, end + 1);
}

function values(text: string, key: string): string[] {
  return [...text.matchAll(new RegExp(`^\\s+(?:- )?${key}: (\\S+)$`, "gm"))].map((match) => match[1]);
}

const sorted = (list: readonly string[]) => [...list].sort();

test("napi builds exactly the supported platforms", () => {
  const platforms = manifest.napi.targets.map((triple) => parseTriple(triple).platformArchABI);
  assert.deepEqual(sorted(platforms), sorted(SUPPORTED_TARGETS));
});

test("the release workflow builds every napi target", () => {
  assert.deepEqual(sorted(values(job("build"), "target")), sorted(manifest.napi.targets));
});

test("the release workflow installs on every supported platform", () => {
  assert.deepEqual(sorted(values(job("test"), "platform")), sorted(SUPPORTED_TARGETS));
});

test("the loader requires the package napi creates for each platform", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "specmint-npm-dirs-"));
  try {
    copyFileSync(path.join(packageDir, "package.json"), path.join(dir, "package.json"));
    const result = spawnSync(napi, ["create-npm-dirs", "--cwd", dir], { encoding: "utf8", shell: process.platform === "win32" });
    assert.equal(result.status, 0, result.stderr);
    for (const target of SUPPORTED_TARGETS) {
      const created = JSON.parse(readFileSync(path.join(dir, "npm", target, "package.json"), "utf8")) as { name: string };
      assert.equal(platformPackageName(manifest.napi.packageName, target), created.name);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
