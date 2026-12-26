#!/usr/bin/env node
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";

import { loadBinding as tryLoadBinding, packageJson, type Binding } from "./binding.mts";
import type { CLIOptions } from "./config.mts";
import { allIndices, generateEntries } from "./generate.mts";
import { loadConfigFile, namePrefix } from "./load.mts";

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
  try {
    return tryLoadBinding();
  } catch (err) {
    fail((err as Error).message);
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

async function configJsonOrFail(configPath: string, cli: CLIOptions): Promise<string | undefined> {
  try {
    return await loadConfigFile(configPath, cli);
  } catch (err) {
    fail((err as Error).message);
  }
}

function entriesOrFail(binding: typeof Binding, options: Binding.ConfigOptionsJs): Binding.ConfigEntryJs[] {
  try {
    return binding.configEntries(options);
  } catch (err) {
    fail((err as Error).message);
  }
}

type Output = { silent: boolean; timings: boolean | undefined; json: boolean };

function printReport(report: Binding.GenerateReportJs, { silent, timings }: Output): void {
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

function printRunError(binding: typeof Binding, message: string, dryRun: boolean | undefined, output: Output): void {
  if (output.json) console.log(binding.runReport(dryRun ?? false, [message], []));
}

function generateAndPrint(
  binding: typeof Binding,
  options: Binding.GenerateOptionsJs,
  entries: Binding.ConfigEntryJs[],
  only: number[],
  output: Output,
  onError: (text: string) => void,
): number[] {
  const failed: number[] = [];
  const errors: string[] = [];
  const configs: string[] = [];
  const fail = (entry: Binding.ConfigEntryJs, message: string) => {
    errors.push(message);
    onError(message);
    failed.push(entries.indexOf(entry));
  };
  generateEntries(binding, options, entries, only, {
    started: (entry) => {
      if (entry.name && !output.silent) console.error(`specmint: generating ${entry.name}`);
    },
    generated: (entry, report) => {
      configs.push(report.json);
      if (!output.json) printReport(report, output);
      if (report.error !== undefined) fail(entry, `${namePrefix(entry)}${report.error}`);
    },
    failed: (entry, message) => {
      configs.push(binding.failedConfigReport(entry.name, message.slice(namePrefix(entry).length)));
      fail(entry, message);
    },
  });
  if (output.json) console.log(binding.runReport(options.dryRun ?? false, errors, configs));
  return failed;
}

async function watchAndGenerate(
  options: Binding.GenerateOptionsJs,
  cli: CLIOptions,
  output: Output,
): Promise<never> {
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
  const printError = (text: string) => console.error(`error: ${text}`);
  const register = (files: string[]) => {
    try {
      watcher.watch(files);
    } catch (err) {
      printError((err as Error).message);
    }
  };
  register([options.configPath]);
  let force = options.force;
  let announced: string | undefined;
  let json: string | undefined;
  let entries: Binding.ConfigEntryJs[] = [];
  let affected: number[] | undefined;
  const failed = new Set<number>();
  const source = () => ({ configPath: options.configPath, configJson: json, input: options.input });
  const run = (only: number[]) =>
    generateAndPrint(binding, { ...options, configJson: json, force }, entries, only, output, printError);
  for (let reload = 0; ; reload++) {
    let loaded = true;
    let targets: Binding.WatchTargetsJs;
    if (affected) {
      targets = binding.watchTargets(source());
      register(targets.files);
      for (const index of affected) failed.delete(index);
      if (failed.size > 0) watcher.runFailed();
      for (const index of run(affected)) failed.add(index);
    } else {
      let loadError: Error | undefined;
      try {
        json = await loadConfigFile(options.configPath, cli, reload);
      } catch (err) {
        json = undefined;
        loadError = err as Error;
      }
      targets = binding.watchTargets(source());
      register(targets.files);
      try {
        if (loadError) throw loadError;
        entries = binding.configEntries(source());
        const all = allIndices(entries);
        failed.clear();
        for (const index of run(all)) failed.add(index);
      } catch (err) {
        entries = [];
        printRunError(binding, (err as Error).message, options.dryRun, output);
        printError((err as Error).message);
        failed.clear();
        loaded = false;
      }
    }
    announce(targets.announcement);
    if (!loaded || failed.size > 0) watcher.runFailed();
    force = undefined;

    while (changes.length === 0) await new Promise<void>((resolve) => (wake = resolve));
    wake = undefined;
    const changed = [...new Set(changes.splice(0).flat())].sort();
    if (!silent) console.error(binding.watchChanged(changed));
    affected =
      entries.length > 0 && targets.specsByConfig.length === entries.length
        ? (binding.watchAffected(targets, changed) ?? undefined)
        : undefined;
  }

  function announce(announcement: string): void {
    if (!silent && announcement !== announced) console.error(announcement);
    announced = announcement;
  }
}

function validate(binding: typeof Binding, options: Binding.ValidateOptionsJs, prefix: string): boolean {
  const silent = options.logLevel === "silent";
  let report: Binding.ValidateReportJs;
  try {
    report = binding.validate(options);
  } catch (err) {
    fail(`${prefix}${(err as Error).message}`);
  }
  if (silent) for (const problem of report.problems) console.error(`error: ${problem.text}`);
  else for (const finding of report.findings) console.error(finding);
  if (report.valid) {
    if (!silent) console.log(`specmint: ${prefix}${report.input} is valid`);
    return true;
  }
  console.error(`specmint: ${prefix}${report.input} has ${report.problems.length} problem(s)`);
  return false;
}

function isJsonReporter(name: string | undefined): boolean {
  if (name === undefined) return false;
  const binding = loadBinding();
  try {
    return binding.isJsonReporter(name);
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
    console.log(packageJson().version);
    return;
  }
  const isValidate = positionals[0] === "validate";
  const inputs = isValidate ? positionals.slice(1) : positionals;
  if (inputs.length > 1) fail(`expected at most one input, got ${inputs.length}`, 2);
  const logLevel = values["log-level"];
  const mode = values.mode;
  const plugins = values.plugins?.split(",").map((name) => name.trim());
  const cli: CLIOptions = {
    config: values.config,
    input: inputs[0],
    watch: values.watch ?? false,
    logLevel: (logLevel ?? "info") as CLIOptions["logLevel"],
    mode: mode as CLIOptions["mode"],
    plugins,
    force: values.force ?? false,
  };

  const found = findConfig(process.cwd(), values.config);
  const configPath = found.kind === "found" ? found.configPath : undefined;
  if (isValidate) {
    for (const flag of ["mode", "plugins", "force", "timings", "watch", "dry-run", "reporter"] as const) {
      if (values[flag] !== undefined) fail(`--${flag} is not a validate option`, 2);
    }
    if (found.kind === "missing") fail(found.error);
    if (!configPath && !inputs[0]) fail(`pass a spec to validate, or run it next to a ${CONFIG_NAMES.join(", ")}`);
    const binding = loadBinding();
    const configJson = configPath ? await configJsonOrFail(configPath, cli) : undefined;
    const entries: { name?: string | null; configJson?: string | null }[] = configPath
      ? entriesOrFail(binding, { configPath, configJson, input: inputs[0] })
      : [{}];
    let valid = true;
    for (const entry of entries) {
      const options: Binding.ValidateOptionsJs = {
        configPath,
        configJson: entry.configJson ?? configJson,
        input: inputs[0],
        cacheDirWithoutConfig: path.join(tmpdir(), "specmint-validate"),
        logLevel,
      };
      if (!validate(binding, options, namePrefix(entry))) valid = false;
    }
    if (!valid) process.exitCode = 1;
    return;
  }
  const output: Output = { silent: logLevel === "silent", timings: values.timings, json: isJsonReporter(values.reporter) };
  const dryRun = values["dry-run"];
  const failRun = (message: string): never => {
    if (output.json) printRunError(loadBinding(), message, dryRun, output);
    fail(message);
  };
  if (!configPath) {
    failRun(found.kind === "missing" ? found.error : `no ${CONFIG_NAMES.join(", ")} found in ${process.cwd()}`);
    return;
  }
  const options: Binding.GenerateOptionsJs = {
    configPath,
    input: inputs[0],
    mode,
    plugins,
    force: values.force,
    logLevel,
    dryRun,
    reportFailures: true,
  };
  if (values.watch) await watchAndGenerate(options, cli, output);

  const binding = loadBinding();
  let entries: Binding.ConfigEntryJs[];
  try {
    options.configJson = await loadConfigFile(configPath, cli);
    entries = binding.configEntries({ configPath, configJson: options.configJson, input: inputs[0] });
  } catch (err) {
    failRun((err as Error).message);
    return;
  }
  const failed = generateAndPrint(binding, options, entries, allIndices(entries), output, (text) =>
    console.error(`specmint: ${text}`),
  );
  if (failed.length > 0) process.exitCode = 1;
}

await main();
