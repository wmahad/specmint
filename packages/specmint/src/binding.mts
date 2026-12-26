import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

import type * as Binding from "../index.js";
import { nodeFileName, platformArchString, platformPackageName } from "./platform.mts";

export type { Binding };

const require = createRequire(import.meta.url);
export const rootDir: string = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

export function packageJson(): { version: string; napi: { binaryName: string } } {
  return require("../package.json") as { version: string; napi: { binaryName: string } };
}

export function loadBinding(): typeof Binding {
  const target = platformArchString();
  if (!target) throw new Error(`unsupported platform ${process.platform}-${process.arch}`);
  const nodePath = path.join(rootDir, nodeFileName(packageJson().napi.binaryName, target));
  if (existsSync(nodePath)) return require(nodePath) as typeof Binding;
  const packageName = platformPackageName(target);
  try {
    return require(packageName) as typeof Binding;
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code !== "MODULE_NOT_FOUND") throw err;
    throw new Error(
      `the platform package ${packageName} is not installed. Reinstall specmint without --no-optional or --omit=optional.`,
    );
  }
}
