#!/usr/bin/env node
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

import type * as Binding from "../index.js";
import { nodeFileName, platformArchString } from "./platform.mts";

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
  -v, --version            Print the version
  -h, --help               Print this help`;

const OPTIONS = {
  config: { type: "string", short: "c" },
  "log-level": { type: "string", short: "l" },
  mode: { type: "string" },
  plugins: { type: "string" },
  force: { type: "boolean" },
  timings: { type: "boolean" },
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
  const nodePath = path.join(rootDir, nodeFileName("specmint", target));
  if (!existsSync(nodePath)) fail(`native binding not found at ${nodePath}. Try reinstalling.`);
  return require(nodePath) as typeof Binding;
}

function findConfig(cwd: string, flag: string | undefined): string | undefined {
  if (flag) {
    const configPath = path.resolve(cwd, flag);
    if (!existsSync(configPath)) fail(`config file ${configPath} does not exist`);
    return configPath;
  }
  for (const name of CONFIG_NAMES) {
    const candidate = path.join(cwd, name);
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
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

async function loadJsConfig(configPath: string): Promise<string> {
  let mod: { default?: unknown };
  try {
    mod = (await import(pathToFileURL(configPath).href)) as { default?: unknown };
  } catch (err) {
    fail(explainImportError(err as NodeJS.ErrnoException, configPath));
  }
  const config = mod.default;
  if (typeof config !== "object" || config === null || Array.isArray(config)) {
    fail(`${configPath} must have a default export that is a config object.`);
  }
  return JSON.stringify(config, (_key, value: unknown) => (value instanceof RegExp ? regexPattern(value) : value));
}

function regexPattern(regex: RegExp): string {
  const flags = [...regex.flags].filter((flag) => "ims".includes(flag)).join("");
  return flags ? `(?${flags})${regex.source}` : regex.source;
}

async function configJson(configPath: string): Promise<string | undefined> {
  return configPath.endsWith(".json") ? undefined : await loadJsConfig(configPath);
}

function validate(options: Binding.ValidateOptionsJs): void {
  const silent = options.logLevel === "silent";
  let report: Binding.ValidateReportJs;
  try {
    report = loadBinding().validate(options);
  } catch (err) {
    fail((err as Error).message);
  }
  for (const problem of report.problems) console.error(`error: ${problem.text}`);
  if (!silent) for (const note of report.notes) console.error(`note: ${note.text}`);
  if (report.valid) {
    if (!silent) console.log(`specmint: ${report.input} is valid`);
    return;
  }
  console.error(`specmint: ${report.input} has ${report.problems.length} problem(s)`);
  process.exitCode = 1;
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

  const configPath = findConfig(process.cwd(), values.config);
  if (isValidate) {
    for (const flag of ["mode", "plugins", "force", "timings"] as const) {
      if (values[flag] !== undefined) fail(`--${flag} is not a validate option`, 2);
    }
    if (!configPath && !inputs[0]) fail(`pass a spec to validate, or run it next to a ${CONFIG_NAMES.join(", ")}`);
    validate({
      configPath,
      configJson: configPath ? await configJson(configPath) : undefined,
      input: inputs[0],
      cacheDirWithoutConfig: path.join(tmpdir(), "specmint-validate"),
      logLevel: values["log-level"],
    });
    return;
  }
  if (!configPath) fail(`no ${CONFIG_NAMES.join(", ")} found in ${process.cwd()}`);
  const options: Binding.GenerateOptionsJs = {
    configPath,
    configJson: await configJson(configPath),
    input: inputs[0],
    mode: values.mode,
    plugins: values.plugins?.split(",").map((name) => name.trim()),
    force: values.force,
    logLevel: values["log-level"],
  };

  let report: Binding.GenerateReportJs;
  try {
    report = loadBinding().generate(options);
  } catch (err) {
    fail((err as Error).message);
  }
  const silent = values["log-level"] === "silent";
  if (!silent) {
    for (const problem of report.problems) console.error(`warning: ${problem.text}`);
    for (const warning of report.warnings) console.error(`warning: ${warning}`);
    for (const note of report.notes) console.error(`note: ${note.text}`);
  }
  if (values.timings || (report.skipped && !silent)) console.error(report.summary);
  if (!silent && !report.skipped) for (const file of report.written) console.log(file);
}

await main();
