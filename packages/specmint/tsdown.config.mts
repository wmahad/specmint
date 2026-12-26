import { defineConfig } from "tsdown";

export default defineConfig({
  entry: ["src/cli.mts", "src/config.mts"],
  format: "esm",
  platform: "node",
  target: "node22",
  dts: true,
  outDir: "dist",
});
