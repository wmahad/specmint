import path from "node:path";

import { loadBinding, type Binding } from "./binding.mts";
import type { CLIOptions, UserConfig } from "./config.mts";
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
  SpecmintConfig,
  TsOptions,
  UserConfig,
  ZodOptions,
} from "./config.mts";

export type BuildOptions = {
  root?: string;
  input?: string;
  mode?: "full" | "types";
  plugins?: string[];
  force?: boolean;
  logLevel?: "silent" | "info" | "debug";
};

export type Finding = { message: string; location: string };

export type ConfigBuild = {
  name?: string;
  files: string[];
  skipped: boolean;
  problems: Finding[];
  warnings: string[];
  notes: Finding[];
};

export type BuildResult = {
  files: string[];
  problems: Finding[];
  warnings: string[];
  notes: Finding[];
  configs: ConfigBuild[];
};

export type Specmint = {
  build(): Promise<BuildResult>;
};

function finding({ message, location }: Finding): Finding {
  return { message, location };
}

export function createSpecmint(config: UserConfig, options: BuildOptions = {}): Specmint {
  return {
    async build(): Promise<BuildResult> {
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
      const failures: string[] = [];
      for (const entry of entries) {
        let report: Binding.GenerateReportJs;
        try {
          report = binding.generate({
            configPath,
            configJson: entry.configJson ?? configJson,
            input: options.input,
            mode: options.mode,
            plugins: options.plugins,
            force: options.force,
            logLevel,
          });
        } catch (err) {
          failures.push(`${namePrefix(entries, entry)}${(err as Error).message}`);
          continue;
        }
        configs.push({
          ...(entry.name ? { name: entry.name } : {}),
          files: report.written,
          skipped: report.skipped,
          problems: report.problems.map(finding),
          warnings: report.warnings,
          notes: report.notes.map(finding),
        });
      }
      if (failures.length > 0) throw new Error(failures.join("\n"));
      return {
        files: configs.flatMap((build) => build.files),
        problems: configs.flatMap((build) => build.problems),
        warnings: configs.flatMap((build) => build.warnings),
        notes: configs.flatMap((build) => build.notes),
        configs,
      };
    },
  };
}
