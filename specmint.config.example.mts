import { defineConfig } from "specmint/config";

export default defineConfig({
  // A local file or an http(s) URL. Set SPECMINT_BASIC_AUTH='user:password' for URLs that need it.
  input: "https://petstore3.swagger.io/api/v3/openapi.json",
  cache: { dir: ".cache/openapi", useEtag: true, useContentHash: true },

  output: {
    path: "./src/gen",
    clean: false,
  },

  adapter: { validate: true },

  // Names every plugin shares: schemas, enum members and operations.
  naming: {
    schema: { case: "PascalCase", preserveValidIdentifier: true },
    enumMember: { strategy: "kubbCompat", digitPrefix: true },
    operation: { case: "PascalCase" },
    // overrides: [{ match: { kind: "schemaName", pattern: "^LegacyPet$" }, rename: "Pet" }],
  },

  // A missing plugin or `false` is off, `true` is on with defaults, an object is on with options.
  plugins: {
    ts: {
      output: { path: "types.ts" },
      enum: { type: "enum" },
      syntaxType: "type",
      overrides: [{ match: { kind: "schemaName", pattern: "Discriminator$" }, enum: { type: "literal" } }],
    },
    faker: { seed: 2 },
    msw: { parser: "faker", baseURL: "*" },
    zod: false,
  },
});
