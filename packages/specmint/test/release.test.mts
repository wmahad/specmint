import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { parseTriple } from "@napi-rs/cli";
import { parse } from "yaml";

import { SUPPORTED_TARGETS, platformPackageName } from "../src/platform.mts";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const manifest = JSON.parse(readFileSync(path.join(packageDir, "package.json"), "utf8")) as {
  napi: { targets: string[] };
};
type Step = { id?: string; uses?: string; with?: Record<string, unknown>; env?: Record<string, string>; run?: string };
type Job = { strategy?: { matrix: { settings: Record<string, string>[] } }; steps: Step[] };
const workflow = parse(readFileSync(path.join(packageDir, "..", "..", ".github", "workflows", "release.yml"), "utf8")) as {
  jobs: Record<string, Job>;
};
const napi = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "napi.cmd" : "napi");

function job(name: string): Job {
  const found = workflow.jobs[name];
  assert.ok(found, `release.yml has no ${name} job`);
  return found;
}

const matrix = (name: string, key: string) => job(name).strategy?.matrix.settings.map((entry) => entry[key]) ?? [];

const sorted = (list: readonly string[]) => [...list].sort();

test("napi builds exactly the supported platforms", () => {
  const platforms = manifest.napi.targets.map((triple) => parseTriple(triple).platformArchABI);
  assert.deepEqual(sorted(platforms), sorted(SUPPORTED_TARGETS));
});

test("the release workflow builds every napi target", () => {
  assert.deepEqual(sorted(matrix("build", "target")), sorted(manifest.napi.targets));
});

test("the release workflow installs on every supported platform", () => {
  assert.deepEqual(sorted(matrix("test", "platform")), sorted(SUPPORTED_TARGETS));
});

test("changesets/action is given its v2 input names", () => {
  const step = job("plan").steps.find((candidate) => candidate.uses?.startsWith("changesets/action@"));
  assert.match(step?.uses ?? "", /^changesets\/action@v2\./);
  assert.deepEqual(sorted(Object.keys(step?.with ?? {})), ["commit-message", "pr-title", "version-script"]);
});

test("the publish gate reads the has-changesets output and needs it to be false", () => {
  const step = job("plan").steps.find((candidate) => candidate.id === "plan");
  assert.equal(step?.env?.HAS_CHANGESETS, "${{ steps.changesets.outputs.has-changesets }}");
  assert.match(step?.run ?? "", /\[ "\$HAS_CHANGESETS" != "false" \]/);
});

test("every platform package is scoped, public and the one the loader requires", () => {
  const dir = mkdtempSync(path.join(tmpdir(), "specmint-npm-dirs-"));
  try {
    copyFileSync(path.join(packageDir, "package.json"), path.join(dir, "package.json"));
    const created = spawnSync(napi, ["create-npm-dirs", "--cwd", dir], { encoding: "utf8", shell: process.platform === "win32" });
    assert.equal(created.status, 0, created.stderr);
    const files = SUPPORTED_TARGETS.map((target) => path.join(dir, "npm", target, "package.json"));
    const scoped = spawnSync(process.execPath, [path.join(packageDir, "scripts", "scope-platform-packages.mts"), ...files], {
      encoding: "utf8",
    });
    assert.equal(scoped.status, 0, scoped.stderr);
    for (const [index, target] of SUPPORTED_TARGETS.entries()) {
      const platformPackage = JSON.parse(readFileSync(files[index], "utf8")) as { name: string; publishConfig?: { access?: string } };
      assert.equal(platformPackage.name, `@specmint/${target}`);
      assert.equal(platformPackage.name, platformPackageName(target));
      assert.equal(platformPackage.publishConfig?.access, "public");
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
