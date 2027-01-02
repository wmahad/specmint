import { defineConfig } from "specmint/config";

export default defineConfig({
  root: ".",
  input: "https://petstore3.swagger.io/api/v3/openapi.json",
  cache: { dir: ".cache/openapi", useEtag: true, useContentHash: true },

  output: {
    path: "./src/gen",
    clean: false,
    defaultBanner: "simple",
    extension: { ".ts": ".js" },
    footer: "// {title} {version}, from {source}",
    format: "auto",
    lint: false,
    postGenerate: [{ name: "types", command: "tsc --noEmit" }],
    barrel: { type: "named" },
  },

  adapter: {
    validate: true,
    discriminator: "preserve",
    dateType: "string",
    integerType: "number",
    unknownType: "unknown",
    emptySchemaType: "unknown",
    contentType: "application/json",
    enums: "inline",
    pathParamsCasing: "camelcase",
    server: { index: 0, variables: {} },
  },

  include: [{ type: "tag", pattern: "pet" }],
  exclude: [{ type: "operationId", pattern: /^delete/i }],

  naming: {
    schema: { case: "PascalCase", preserveValidIdentifier: true },
    operation: { case: "PascalCase" },
  },

  plugins: {
    ts: {
      output: { path: "types.ts", banner: "/* oxlint-disable */" },
      enum: { type: "enum", keyCasing: "pascalCase" },
      syntaxType: "type",
      optionalType: "questionToken",
      arrayType: "array",
      operations: "export",
      overrides: [{ match: { kind: "schemaName", pattern: "Discriminator$" }, enum: { type: "literal" } }],
    },
    faker: { seed: 2, locale: "de", typeMode: "inferred", dateParser: "faker", regexGenerator: "faker" },
    msw: { parser: "faker", baseURL: "*" },
    zod: { mini: false, compile: { strict: true }, typeGuards: { is: true, assert: true } },
    client: { output: { path: "clients", barrel: { type: "named", namespace: true } }, transport: "axios", baseURL: "https://petstore3.swagger.io/api/v3", throwOnErrorDefault: true, returnType: "full", validator: false },
    reactQuery: {
      hooks: true,
      query: { methods: ["GET"] },
      mutation: { methods: ["POST", "PUT", "PATCH", "DELETE"] },
      queryKey: { preset: "url", prefix: ["petstore"] },
      mutationKey: { template: ["petstore", "{operationId}", "{default}"] },
      suspense: true,
      infinite: {
        queryParam: "tags",
        initialPageParam: ["dog"],
        getNextPageParam: "(_lastPage, _allPages, tags) => (tags.includes('dog') ? ['cat'] : undefined)",
      },
      customOptions: { importPath: "./useCustomHookOptions", name: "useCustomHookOptions" },
      returnType: "data",
    },
    vueQuery: {
      output: { path: "vue-hooks", barrel: false },
      hooks: true,
      query: { methods: ["GET"] },
      mutation: { methods: ["POST", "PUT", "PATCH", "DELETE"] },
      queryKey: { preset: "url" },
      mutationKey: { preset: "url" },
      infinite: {
        queryParam: "tags",
        initialPageParam: ["dog"],
        getNextPageParam: "(_lastPage, _allPages, tags) => (tags.includes('dog') ? ['cat'] : undefined)",
      },
      customOptions: { importPath: "./useCustomHookOptions", name: "useCustomHookOptions" },
      returnType: "data",
    },
  },
});
