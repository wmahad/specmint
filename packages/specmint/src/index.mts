import path from "node:path";

import { loadBinding, type Binding } from "./binding.mts";
import type { CLIOptions, UserConfig } from "./config.mts";
import { allIndices, generateEntries } from "./generate.mts";
import { namePrefix, resolveConfig } from "./load.mts";

export { defineConfig } from "./config.mts";
export type {
  CLIOptions,
  ClientOptions,
  Config,
  ConfigFunction,
  Configs,
  FakerOptions,
  Filter,
  MaybePromise,
  MswOptions,
  NamedConfig,
  ReactQueryOptions,
  SpecmintConfig,
  TsOptions,
  UserConfig,
  VueQueryOptions,
  ZodOptions,
} from "./config.mts";

export type BuildOptions = Partial<Pick<CLIOptions, "input" | "mode" | "plugins" | "force" | "logLevel">> & {
  root?: string;
};

export type Finding = { message: string; location: string };

export type ConfigBuild = {
  name?: string;
  files: string[];
  skipped: boolean;
  problems: Finding[];
  warnings: string[];
  notes: Finding[];
  error?: string;
};

export type BuildResult = {
  files: string[];
  problems: Finding[];
  warnings: string[];
  notes: Finding[];
  errors: string[];
  configs: ConfigBuild[];
};

export class BuildError extends Error {
  override name = "BuildError";
  readonly result: BuildResult;

  constructor(result: BuildResult) {
    super(result.errors.join("\n"));
    this.result = result;
  }
}

export type Specmint = {
  build(): Promise<BuildResult>;
  safeBuild(): Promise<BuildResult>;
};

function finding({ message, location }: Finding): Finding {
  return { message, location };
}

function named(entry: Binding.ConfigEntryJs): Pick<ConfigBuild, "name"> {
  return entry.name ? { name: entry.name } : {};
}

export function createSpecmint(config: UserConfig, options: BuildOptions = {}): Specmint {
  async function safeBuild(): Promise<BuildResult> {
    const root = path.resolve(options.root ?? process.cwd());
    const logLevel = options.logLevel ?? "silent";
    const cli: CLIOptions = {
      input: options.input,
      watch: false,
      logLevel,
      mode: options.mode,
      plugins: options.plugins,
      force: options.force ?? false,
    };
    const configJson = await resolveConfig(config, cli, "createSpecmint's config");
    const configPath = path.join(root, "specmint.config.json");
    const binding = loadBinding();
    const entries = binding.configEntries({ configPath, configJson, input: options.input });
    const configs: ConfigBuild[] = [];
    const errors: string[] = [];
    const generateOptions = {
      configPath,
      configJson,
      input: options.input,
      mode: options.mode,
      plugins: options.plugins,
      force: options.force,
      logLevel,
      reportFailures: true,
    };
    generateEntries(binding, generateOptions, entries, allIndices(entries), {
      generated: (entry, report) => {
        const error = report.error === undefined ? undefined : `${namePrefix(entry)}${report.error}`;
        if (error !== undefined) errors.push(error);
        configs.push({
          ...named(entry),
          files: report.written,
          skipped: report.skipped,
          problems: report.problems.map(finding),
          warnings: report.warnings,
          notes: report.notes.map(finding),
          ...(error === undefined ? {} : { error }),
        });
      },
      failed: (entry, error) => {
        errors.push(error);
        configs.push({ ...named(entry), files: [], skipped: false, problems: [], warnings: [], notes: [], error });
      },
    });
    return {
      files: configs.flatMap((build) => build.files),
      problems: configs.flatMap((build) => build.problems),
      warnings: configs.flatMap((build) => build.warnings),
      notes: configs.flatMap((build) => build.notes),
      errors,
      configs,
    };
  }

  return {
    safeBuild,
    async build(): Promise<BuildResult> {
      const result = await safeBuild();
      if (result.errors.length > 0) throw new BuildError(result);
      return result;
    },
  };
}
