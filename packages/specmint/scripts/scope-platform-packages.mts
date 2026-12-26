import { readFileSync, writeFileSync } from "node:fs";

import { platformPackageName } from "../src/platform.mts";

const { napi } = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8")) as {
  napi: { packageName: string };
};

for (const file of process.argv.slice(2)) {
  const source = readFileSync(file, "utf8");
  writeFileSync(file, source.replaceAll(`${napi.packageName}-`, platformPackageName("")));
}
