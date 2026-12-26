import { pathToFileURL } from "node:url";

import type { CLIOptions } from "./config.mts";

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

function isObject(value: unknown): boolean {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export async function resolveConfig(value: unknown, cli: CLIOptions, what: string): Promise<string> {
  const config = await (typeof value === "function" ? (value as (cli: CLIOptions) => unknown)(cli) : value);
  const valid = Array.isArray(config) ? config.every(isObject) : isObject(config);
  if (!valid) {
    throw new Error(
      `${what} must be a config object or an array of named configs, or a function or promise that returns one.`,
    );
  }
  return JSON.stringify(config, (key, item: unknown) => {
    if (typeof item === "function" || typeof item === "symbol") {
      throw new Error(`${what} has a ${typeof item} at \`${key}\`, which can't be passed to the generator.`);
    }
    return item instanceof RegExp ? regexPattern(item) : item;
  });
}

function regexPattern(regex: RegExp): string {
  const flags = [...regex.flags].filter((flag) => "ims".includes(flag)).join("");
  return flags ? `(?${flags})${regex.source}` : regex.source;
}

export async function loadConfigFile(configPath: string, cli: CLIOptions, reload = 0): Promise<string | undefined> {
  if (configPath.endsWith(".json")) return undefined;
  const url = pathToFileURL(configPath);
  if (reload > 0) url.search = `?reload=${reload}`;
  let mod: { default?: unknown };
  try {
    mod = (await import(url.href)) as { default?: unknown };
  } catch (err) {
    throw new Error(explainImportError(err as NodeJS.ErrnoException, configPath));
  }
  return resolveConfig(mod.default, cli, `the default export of ${configPath}`);
}

export function namePrefix(entry: { name?: string | null }): string {
  return entry.name ? `${entry.name}: ` : "";
}
