import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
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
type Step = { name?: string; id?: string; if?: string; uses?: string; with?: Record<string, unknown>; env?: Record<string, string>; run?: string };
type Job = { if?: string; env?: Record<string, string>; strategy?: { matrix: { settings: Record<string, string>[]; exclude?: string } }; steps: Step[] };
const github = path.join(packageDir, "..", "..", ".github");
const workflow = parse(readFileSync(path.join(github, "workflows", "release.yml"), "utf8")) as {
  on: { pull_request: { paths: string[] } };
  env?: Record<string, string>;
  jobs: Record<string, Job>;
};
const napi = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "napi.cmd" : "napi");

function job(name: string): Job {
  const found = workflow.jobs[name];
  assert.ok(found, `release.yml has no ${name} job`);
  return found;
}

const settings = (name: string) => job(name).strategy?.matrix.settings ?? [];
const matrix = (name: string, key: string) =>
  settings(name).flatMap((entry) => [entry[key], entry[`extra_${key}`]].filter((value) => value !== undefined));

const sorted = (list: readonly string[]) => [...list].sort();

test("pull requests skip the macOS jobs, which only a release runs", () => {
  for (const name of ["build", "test"]) {
    const macos = settings(name).filter((entry) => entry.host.startsWith("macos"));
    const exclude = job(name).strategy?.matrix.exclude ?? "";
    const found = /^\$\{\{ github\.event_name == 'pull_request' && fromJSON\('(.*)'\) \|\| fromJSON\('\[\]'\) \}\}$/.exec(exclude);
    assert.ok(found, `${name} has no pull-request-only exclude`);
    assert.deepEqual(JSON.parse(found[1]), macos.map((entry) => ({ settings: entry })));
  }
  const steps = job("pack").steps;
  const leaveOut = steps.findIndex((step) => step.if === "github.event_name == 'pull_request'" && step.run?.includes("-apple-darwin"));
  const layOut = steps.findIndex((step) => step.run?.includes("napi artifacts"));
  assert.ok(leaveOut !== -1 && leaveOut < layOut, "a pull request's pack leaves out the macOS targets before napi artifacts");
});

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

test("macOS takes one build job and one install job, each covering both architectures", () => {
  for (const name of ["build", "test"]) {
    assert.deepEqual(settings(name).map((entry) => entry.host).filter((host) => host.startsWith("macos")), ["macos-26"]);
  }
  const build = job("build").steps;
  assert.ok(build.some((step) => step.run?.endsWith("--target ${{ matrix.settings.extra_target }}")));
  assert.ok(build.some((step) => step.with?.name === "bindings-${{ matrix.settings.extra_target }}"));
  const install = job("test").steps;
  assert.ok(install.some((step) => step.with?.architecture === "${{ matrix.settings.extra_arch }}"));
  assert.ok(install.some((step) => step.env?.PLATFORM === "${{ matrix.settings.extra_platform }}" && step.run === 'bash -c "$SMOKE"'));
});

test("pull requests that change what is packaged or published run the release workflow", () => {
  const { paths } = workflow.on.pull_request;
  const covered = (file: string) => paths.some((pattern) => path.matchesGlob(file, pattern));
  const sources = ["src", "scripts"].flatMap((dir) =>
    readdirSync(path.join(packageDir, dir), { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile())
      .map((entry) => path.relative(path.join(packageDir, "..", ".."), path.join(entry.parentPath, entry.name)))
      .map((file) => file.split(path.sep).join("/")),
  );
  const uncovered = [
    ...sources,
    "packages/specmint/package.json",
    "packages/specmint/tsdown.config.mts",
    ".cargo/config.toml",
    ".github/workflows/release.yml",
    ".github/zig-requirements.txt",
    ".github/actions/setup-js/action.yml",
    ".github/actions/setup-rust/action.yml",
  ].filter((file) => !covered(file));
  assert.deepEqual(uncovered, []);
});

test("every workflow job sets up Node, pnpm and Rust through the shared actions", () => {
  const shared = ["setup-js", "setup-rust"].flatMap((name) => {
    const source = readFileSync(path.join(github, "actions", name, "action.yml"), "utf8");
    assert.doesNotMatch(source, /secrets\./);
    return (parse(source) as { runs: { steps: Step[] } }).runs.steps;
  });
  const wrapped = shared.flatMap((step) => step.uses?.split("@")[0] ?? []);
  assert.deepEqual(sorted(wrapped), ["Swatinem/rust-cache", "actions/setup-node", "dtolnay/rust-toolchain", "pnpm/action-setup"]);
  for (const step of shared.filter((candidate) => candidate.uses)) {
    assert.match(step.uses ?? "", /@(stable|v\d+\.\d+\.\d+)$/);
  }
  for (const file of ["ci.yml", "release.yml"]) {
    const { jobs } = parse(readFileSync(path.join(github, "workflows", file), "utf8")) as { jobs: Record<string, Job> };
    for (const [name, { steps }] of Object.entries(jobs)) {
      const repeated = steps.filter(
        (step) => wrapped.includes(step.uses?.split("@")[0] ?? "") || step.run === "pnpm install --frozen-lockfile",
      );
      assert.deepEqual(repeated, [], `${file} job ${name} repeats a shared setup step`);
      const local = steps.findIndex((step) => step.uses?.startsWith("./"));
      if (local !== -1) {
        assert.ok(steps.slice(0, local).some((step) => step.uses?.startsWith("actions/checkout@")), `${file} job ${name}`);
      }
    }
  }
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

const posix = { skip: process.platform === "win32" };

function withTempDir(run: (dir: string) => void) {
  const dir = mkdtempSync(path.join(tmpdir(), "specmint-release-"));
  try {
    run(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function stub(dir: string, name: string, script: string) {
  mkdirSync(path.join(dir, "bin"), { recursive: true });
  writeFileSync(path.join(dir, "bin", name), `#!/bin/sh\n${script}\n`);
  chmodSync(path.join(dir, "bin", name), 0o755);
}

const stubbedEnv = (dir: string, env: Record<string, string>) => ({
  ...process.env,
  PATH: `${path.join(dir, "bin")}${path.delimiter}${process.env.PATH}`,
  NPM_RETRY_DELAY_MS: "0",
  ...env,
});

const notFound = 'echo "npm error code E404" >&2; exit 1';

function plan(npm: string, hasChangesets: string, hasToken: string) {
  const script = job("plan").steps.find((candidate) => candidate.id === "plan")?.run ?? "";
  let outcome = { status: null as number | null, output: "" };
  withTempDir((dir) => {
    stub(dir, "npm", npm);
    stub(dir, "gh", "exit 0");
    const outputs = path.join(dir, "outputs");
    writeFileSync(outputs, "");
    const env = stubbedEnv(dir, { VERSION: "0.1.0", HAS_CHANGESETS: hasChangesets, HAS_NPM_TOKEN: hasToken, GITHUB_OUTPUT: outputs });
    const result = spawnSync("bash", ["-e", "-c", script], { cwd: path.join(packageDir, "..", ".."), env, encoding: "utf8" });
    outcome = { status: result.status, output: readFileSync(outputs, "utf8") };
  });
  return outcome;
}

test("the publish job runs only with a token, an unpublished version and no changesets", posix, () => {
  assert.equal(
    job("publish").if,
    "${{ !cancelled() && needs.plan.outputs.publish == 'true' && needs.test.result == 'success' }}",
  );
  assert.match(plan(notFound, "false", "true").output, /^publish=true$/m);
  assert.match(plan(notFound, "false", "false").output, /^publish=false$/m);
  assert.match(plan(notFound, "true", "true").output, /^publish=false$/m);
  assert.match(plan("echo 0.1.0", "false", "true").output, /^publish=false$/m);
  for (const failing of [plan(notFound, "", "true"), plan("echo ECONNRESET >&2; exit 1", "false", "true")]) {
    assert.notEqual(failing.status, 0);
    assert.doesNotMatch(failing.output, /publish=true/);
  }
});

test("only the publish job is given the npm token", () => {
  const uses = Object.entries(workflow.jobs).flatMap(([name, { steps, env }]) =>
    [{ env }, ...steps].flatMap((step) =>
      [...JSON.stringify(step).matchAll(/secrets\.NPM_TOKEN[^}]*/g)].map((match) => `${name}: ${match[0].trim()}`),
    ),
  );
  assert.deepEqual(uses, ["plan: secrets.NPM_TOKEN != ''", "publish: secrets.NPM_TOKEN"]);
  assert.doesNotMatch(JSON.stringify(workflow.env), /NPM_TOKEN/);
});

test("the scope rewrite covers index.js and the main package's optional dependencies", () => {
  const runs = Object.values(workflow.jobs).flatMap(({ steps }) => steps.map((step) => step.run ?? "")).join("\n");
  assert.match(runs, /scope-platform-packages\.mts index\.js$/m);
  assert.match(runs, /scope-platform-packages\.mts package\.json npm\/\*\/package\.json/);
  withTempDir((dir) => {
    const loader = path.join(dir, "index.js");
    const main = path.join(dir, "package.json");
    writeFileSync(loader, "require('@specmint/platform-darwin-x64')");
    writeFileSync(main, JSON.stringify({ optionalDependencies: { "@specmint/platform-darwin-x64": "0.1.0" } }));
    const result = spawnSync(process.execPath, [path.join(packageDir, "scripts", "scope-platform-packages.mts"), loader, main]);
    assert.equal(result.status, 0);
    assert.equal(readFileSync(loader, "utf8"), "require('@specmint/darwin-x64')");
    assert.deepEqual(JSON.parse(readFileSync(main, "utf8")).optionalDependencies, { "@specmint/darwin-x64": "0.1.0" });
  });
});

function publish(publishedFrom: string) {
  let outcome = { status: null as number | null, published: "", stderr: "" };
  withTempDir((dir) => {
    const tarballs = ["@specmint/darwin-x64", "specmint"].map((name, index) => {
      const root = path.join(dir, String(index));
      mkdirSync(path.join(root, "package"), { recursive: true });
      writeFileSync(path.join(root, "package", "package.json"), JSON.stringify({ name, version: "0.1.0" }));
      const tarball = path.join(dir, `${index}.tgz`);
      assert.equal(spawnSync("tar", ["-czf", tarball, "-C", root, "package"]).status, 0);
      return tarball;
    });
    const payload = { predicate: { buildDefinition: { resolvedDependencies: [{ digest: { gitCommit: publishedFrom } }] } } };
    const attestation = {
      predicateType: "https://slsa.dev/provenance/v1",
      bundle: { dsseEnvelope: { payload: Buffer.from(JSON.stringify(payload)).toString("base64") } },
    };
    const url = `data:application/json,${encodeURIComponent(JSON.stringify({ attestations: [attestation] }))}`;
    const log = path.join(dir, "log");
    writeFileSync(log, "");
    stub(
      dir,
      "npm",
      `if [ "$1" = publish ]; then basename "$2" >> "${log}"; exit 0; fi
case "$2 $3" in
  "@specmint/darwin-x64@0.1.0 version") echo 0.1.0 ;;
  "@specmint/darwin-x64@0.1.0 dist.attestations.url") echo '${url}' ;;
  *) ${notFound} ;;
esac`,
    );
    const script = path.join(packageDir, "scripts", "npm-release.mts");
    const result = spawnSync(process.execPath, [script, "publish", ...tarballs], {
      env: stubbedEnv(dir, { GITHUB_SHA: "abc" }),
      encoding: "utf8",
    });
    outcome = { status: result.status, published: readFileSync(log, "utf8"), stderr: result.stderr };
  });
  return outcome;
}

test("a partial publish is finished only from the commit that started it", posix, () => {
  const resumed = publish("abc");
  assert.equal(resumed.status, 0, resumed.stderr);
  assert.equal(resumed.published, "1.tgz\n");
  const moved = publish("def");
  assert.notEqual(moved.status, 0);
  assert.equal(moved.published, "");
  assert.match(moved.stderr, /Re-run the original release run/);
});

test("publish hands npm each tarball as an absolute file path, not a git shorthand", posix, () => {
  withTempDir((dir) => {
    const work = path.join(dir, "work");
    mkdirSync(path.join(work, "tarballs", "package"), { recursive: true });
    writeFileSync(path.join(work, "tarballs", "package", "package.json"), JSON.stringify({ name: "@specmint/darwin-arm64", version: "0.1.0" }));
    const made = spawnSync("tar", ["-czf", "specmint-darwin-arm64-0.1.0.tgz", "package"], { cwd: path.join(work, "tarballs") });
    assert.equal(made.status, 0, String(made.stderr));
    const calls = path.join(dir, "calls");
    stub(dir, "npm", `if [ "$1" = view ]; then ${notFound}; fi\necho "$@" >> "${calls}"`);
    const result = spawnSync(process.execPath, [path.join(packageDir, "scripts", "npm-release.mts"), "publish", "tarballs/specmint-darwin-arm64-0.1.0.tgz"], {
      cwd: work,
      encoding: "utf8",
      env: stubbedEnv(dir, { GITHUB_SHA: "abc" }),
    });
    assert.equal(result.status, 0, result.stderr);
    const published = readFileSync(calls, "utf8").trim().split(" ");
    assert.equal(published[0], "publish");
    assert.equal(published[1], path.join(realpathSync(work), "tarballs", "specmint-darwin-arm64-0.1.0.tgz"));
  });
});
