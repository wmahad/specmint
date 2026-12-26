#!/usr/bin/env node
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

import type * as Binding from "../index.js";
import { nodeFileName, platformArchString, platformPackageName } from "./platform.mts";

const require = createRequire(import.meta.url);
const rootDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

const CONFIG_NAMES = [
  "specmint.config.mts",
  "specmint.config.ts",
  "specmint.config.js",
  "specmint.config.mjs",
  "specmint.config.json",
];

const HELP = `Usage: specmint [options] [input]
       specmint validate [options] [input]

Generates TypeScript files from an OpenAPI spec.

Commands:
  validate                 Check the spec for problems without generating anything.
                           Exits 0 when it has none, 1 when it has some; notes never change it.
                           Takes -c and -l; silent prints only the problems, not notes

Arguments:
  input                    Spec file, URL or git+<repo>#<ref>:<path> to read instead of the config's input

Options:
  -c, --config <path>      Config file (default: the first of ${CONFIG_NAMES.join(", ")})
  -l, --log-level <level>  silent prints only errors, info (default) also prints the files written,
                           debug also prints each stage
      --mode <mode>        full (default), or types to skip the plugins that write test data
      --plugins <names>    Comma-separated plugins to run, ignoring the config's on/off switches
      --force              Regenerate even when the spec is unchanged
      --timings            Print how long each stage took
  -w, --watch              Generate again whenever the config or a local spec file changes
      --dry-run            List the files a run would create, change or remove, without writing anything
      --reporter <name>    text (default), or json to print one JSON report per run on stdout
  -v, --version            Print the version
  -h, --help               Print this help`;

const OPTIONS = {
  config: { type: "string", short: "c" },
  "log-level": { type: "string", short: "l" },
  mode: { type: "string" },
  plugins: { type: "string" },
  force: { type: "boolean" },
  timings: { type: "boolean" },
  watch: { type: "boolean", short: "w" },
  "dry-run": { type: "boolean" },
  reporter: { type: "string" },
  version: { type: "boolean", short: "v" },
  help: { type: "boolean", short: "h" },
} as const;

function fail(message: string, code = 1): never {
  console.error(`specmint: ${message}`);
  process.exit(code);
}

function parseFlags() {
  try {
    return parseArgs({ options: OPTIONS, allowPositionals: true });
  } catch (err) {
    fail(`${(err as Error).message}\nRun \`specmint --help\` for the options.`, 2);
  }
}

function loadBinding(): typeof Binding {
  const target = platformArchString();
  if (!target) fail(`unsupported platform ${process.platform}-${process.arch}`);
  const { napi } = require("../package.json") as { napi: { binaryName: string } };
  const nodePath = path.join(rootDir, nodeFileName(napi.binaryName, target));
  if (existsSync(nodePath)) return require(nodePath) as typeof Binding;
  const packageName = platformPackageName(target);
  try {
    return require(packageName) as typeof Binding;
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code !== "MODULE_NOT_FOUND") throw err;
    fail(`the platform package ${packageName} is not installed. Reinstall specmint without --no-optional or --omit=optional.`);
  }
}

type FoundConfig = { kind: "found"; configPath: string } | { kind: "none" } | { kind: "missing"; error: string };

function findConfig(cwd: string, flag: string | undefined): FoundConfig {
  if (flag) {
    const configPath = path.resolve(cwd, flag);
    if (!existsSync(configPath)) return { kind: "missing", error: `config file ${configPath} does not exist` };
    return { kind: "found", configPath };
  }
  const configPath = CONFIG_NAMES.map((name) => path.join(cwd, name)).find((candidate) => existsSync(candidate));
  return configPath ? { kind: "found", configPath } : { kind: "none" };
}

function explainImportError(err: NodeJS.ErrnoException, configPath: string): string {
  const typeStrippingMissing =
    err.code === "ERR_UNKNOWN_FILE_EXTENSION" ||
    err.code === "ERR_UNSUPPORTED_NODE_MODULES_TYPE_STRIPPING";
  if (/\.m?ts$/.test(configPath) && typeStrippingMissing) {
    return (
      `couldn't load ${configPath}: Node ${process.version} can't import .ts files. ` +
      "Upgrade Node (22.18+ or 23.6+), or rename the config to specmint.config.mjs.\n" +
      `  original error: ${err.message}`
    );
  }
  return `failed to load ${configPath}: ${err.message}`;
}

async function loadJsConfig(configPath: string, reload: number): Promise<string> {
  const url = pathToFileURL(configPath);
  if (reload > 0) url.search = `?reload=${reload}`;
  let mod: { default?: unknown };
  try {
    mod = (await import(url.href)) as { default?: unknown };
  } catch (err) {
    throw new Error(explainImportError(err as NodeJS.ErrnoException, configPath));
  }
  const config = mod.default;
  if (typeof config !== "object" || config === null || Array.isArray(config)) {
    throw new Error(`${configPath} must have a default export that is a config object.`);
  }
  return JSON.stringify(config, (_key, value: unknown) => (value instanceof RegExp ? regexPattern(value) : value));
}

function regexPattern(regex: RegExp): string {
  const flags = [...regex.flags].filter((flag) => "ims".includes(flag)).join("");
  return flags ? `(?${flags})${regex.source}` : regex.source;
}

async function configJson(configPath: string, reload = 0): Promise<string | undefined> {
  return configPath.endsWith(".json") ? undefined : await loadJsConfig(configPath, reload);
}

async function configJsonOrFail(configPath: string): Promise<string | undefined> {
  try {
    return await configJson(configPath);
  } catch (err) {
    fail((err as Error).message);
  }
}

type Output = { silent: boolean; timings: boolean | undefined; json: boolean };

function printReport(report: Binding.GenerateReportJs, output: Output): void {
  printOutcome(report, output);
  if (report.error !== undefined) throw new ReportedFailure(report.error);
}

function printOutcome(report: Binding.GenerateReportJs, { silent, timings, json }: Output): void {
  if (json) {
    console.log(report.json);
    return;
  }
  if (!silent) for (const finding of report.findings) console.error(finding);
  if (timings || (report.skipped && !silent)) console.error(report.summary);
  if (silent) return;
  if (report.dryRun) {
    for (const line of report.changes) console.log(line);
    for (const line of report.passes) console.error(line);
    console.error(report.dryRunSummary);
  } else if (!report.skipped) {
    for (const file of report.written) console.log(file);
    for (const line of report.passes) console.error(line);
  }
}

class ReportedFailure extends Error {}

function printError(err: Error, dryRun: boolean | undefined, output: Output, prefix: string): void {
  if (output.json && !(err instanceof ReportedFailure)) console.log(loadBinding().errorReport(err.message, dryRun ?? false));
  console.error(`${prefix}: ${err.message}`);
}

async function watchAndGenerate(options: Binding.GenerateOptionsJs, output: Output): Promise<never> {
  const binding = loadBinding();
  const { silent } = output;
  const changes: string[][] = [];
  let wake: (() => void) | undefined;
  const watcher = new binding.Watcher(
    (changed) => {
      changes.push(changed);
      wake?.();
    },
    (text) => console.error(`error: ${text}`),
  );
  process.on("SIGINT", () => {
    watcher.close();
    process.exit(0);
  });
  const register = (files: string[]) => {
    try {
      watcher.watch(files);
    } catch (err) {
      console.error(`error: ${(err as Error).message}`);
    }
  };
  register([options.configPath]);
  let force = options.force;
  let announced: string | undefined;
  for (let reload = 0; ; reload++) {
    let json: string | undefined;
    let loadError: Error | undefined;
    try {
      json = await configJson(options.configPath, reload);
    } catch (err) {
      loadError = err as Error;
    }
    const targets = binding.watchTargets({ configPath: options.configPath, configJson: json, input: options.input });
    register(targets.files);
    try {
      if (loadError) throw loadError;
      printReport(binding.generate({ ...options, configJson: json, force }), output);
    } catch (err) {
      printError(err as Error, options.dryRun, output, "error");
      watcher.runFailed();
    }
    force = undefined;
    const announcement = targets.announcement;
    if (!silent && announcement !== announced) console.error(announcement);
    announced = announcement;

    while (changes.length === 0) await new Promise<void>((resolve) => (wake = resolve));
    wake = undefined;
    const changed = [...new Set(changes.splice(0).flat())].sort();
    if (!silent) console.error(binding.watchChanged(changed));
  }
}

function validate(options: Binding.ValidateOptionsJs): void {
  const silent = options.logLevel === "silent";
  let report: Binding.ValidateReportJs;
  try {
    report = loadBinding().validate(options);
  } catch (err) {
    fail((err as Error).message);
  }
  if (silent) for (const problem of report.problems) console.error(`error: ${problem.text}`);
  else for (const finding of report.findings) console.error(finding);
  if (report.valid) {
    if (!silent) console.log(`specmint: ${report.input} is valid`);
    return;
  }
  console.error(`specmint: ${report.input} has ${report.problems.length} problem(s)`);
  process.exitCode = 1;
}

function isJsonReporter(name: string | undefined): boolean {
  if (name === undefined) return false;
  try {
    return loadBinding().isJsonReporter(name);
  } catch (err) {
    fail((err as Error).message, 2);
  }
}

async function main(): Promise<void> {
  const { values, positionals } = parseFlags();
  if (values.help) {
    console.log(HELP);
    return;
  }
  if (values.version) {
    console.log((require("../package.json") as { version: string }).version);
    return;
  }
  const isValidate = positionals[0] === "validate";
  const inputs = isValidate ? positionals.slice(1) : positionals;
  if (inputs.length > 1) fail(`expected at most one input, got ${inputs.length}`, 2);

  const found = findConfig(process.cwd(), values.config);
  const configPath = found.kind === "found" ? found.configPath : undefined;
  if (isValidate) {
    if (found.kind === "missing") fail(found.error);
    for (const flag of ["mode", "plugins", "force", "timings", "watch", "dry-run", "reporter"] as const) {
      if (values[flag] !== undefined) fail(`--${flag} is not a validate option`, 2);
    }
    if (!configPath && !inputs[0]) fail(`pass a spec to validate, or run it next to a ${CONFIG_NAMES.join(", ")}`);
    validate({
      configPath,
      configJson: configPath ? await configJsonOrFail(configPath) : undefined,
      input: inputs[0],
      cacheDirWithoutConfig: path.join(tmpdir(), "specmint-validate"),
      logLevel: values["log-level"],
    });
    return;
  }
  const output: Output = { silent: values["log-level"] === "silent", timings: values.timings, json: isJsonReporter(values.reporter) };
  if (!configPath) {
    const message = found.kind === "missing" ? found.error : `no ${CONFIG_NAMES.join(", ")} found in ${process.cwd()}`;
    if (output.json) console.log(loadBinding().errorReport(message, values["dry-run"] ?? false));
    fail(message);
  }
  const options: Binding.GenerateOptionsJs = {
    configPath,
    input: inputs[0],
    mode: values.mode,
    plugins: values.plugins?.split(",").map((name) => name.trim()),
    force: values.force,
    logLevel: values["log-level"],
    dryRun: values["dry-run"],
    reportFailures: true,
  };
  if (values.watch) await watchAndGenerate(options, output);

  try {
    options.configJson = await configJson(configPath);
    printReport(loadBinding().generate(options), output);
  } catch (err) {
    printError(err as Error, options.dryRun, output, "specmint");
    process.exitCode = 1;
  }
}

await main();
