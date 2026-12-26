import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const fixtures = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures");

const mswStub = [
  "declare module 'msw' {",
  "  export type HttpHandler = { readonly info: object };",
  "  export type Info = { request: Request; params: Record<string, string | readonly string[] | undefined> };",
  "  type Resolver = (info: Info) => Response | Promise<Response>;",
  "  type Method = (path: string, resolver: Resolver) => HttpHandler;",
  "  export const http: { all: Method; get: Method; post: Method; put: Method; patch: Method; delete: Method; head: Method; options: Method };",
  "  export class HttpResponse<T = unknown> extends Response {",
  "    constructor(body?: BodyInit | null, init?: ResponseInit);",
  "    static json<T>(body: T, init?: ResponseInit): HttpResponse<T>;",
  "    static text(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static xml(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "    static html(body?: string | null, init?: ResponseInit): HttpResponse<string>;",
  "  }",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-barrels-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

const specs = readdirSync(fixtures).filter((file) => file.endsWith(".openapi.yaml") && file !== "broken.openapi.yaml" && file !== "flags-broken.openapi.yaml");

type Plugins = Record<string, unknown>;

const settings: { label: string; barrel: unknown; plugins: Plugins }[] = [
  { label: "root-named", barrel: { type: "named" }, plugins: {} },
  { label: "root-all", barrel: { type: "all" }, plugins: {} },
  { label: "client-all", barrel: { type: "named" }, plugins: { client: { output: { path: "clients", barrel: { type: "all" } } } } },
  { label: "client-nested", barrel: { type: "all" }, plugins: { client: { output: { path: "api/clients", barrel: { type: "named", nested: true } } } } },
  { label: "client-namespace", barrel: { type: "named" }, plugins: { client: { output: { path: "clients", barrel: { type: "all", namespace: true } } } } },
  { label: "client-at-root", barrel: { type: "named" }, plugins: { client: { output: { path: "." } } } },
  { label: "client-off", barrel: { type: "named" }, plugins: { client: { output: { path: "clients", barrel: false } } } },
  { label: "hooks-namespace", barrel: { type: "all" }, plugins: { reactQuery: { hooks: true, output: { path: "hooks", barrel: { type: "named", namespace: true } } } } },
  { label: "ts-off", barrel: { type: "named" }, plugins: { ts: { output: { path: "types.ts", barrel: false } } } },
  { label: "enums", barrel: { type: "named" }, plugins: { ts: { enum: { type: "enum" } } } },
  { label: "const-enums", barrel: { type: "all" }, plugins: { ts: { enum: { type: "constEnum" } } } },
];

const thorough = new Set(["petstore", "tiny", "colliding-names", "awkward-names", "discriminators"]);

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generate(project: string, spec: string, barrel: unknown, plugins: Plugins) {
  mkdirSync(project);
  copyFileSync(path.join(fixtures, spec), path.join(project, "spec.yaml"));
  writeFileSync(path.join(project, "stubs.d.ts"), mswStub);
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, barrel },
      plugins: { ts: true, faker: true, msw: true, zod: true, client: true, reactQuery: { hooks: true }, ...plugins },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return generated.stderr;
}

function rootNames(project: string): { values: string[]; types: string[] } {
  const values: string[] = [];
  const types: string[] = [];
  for (const line of readFileSync(path.join(project, "gen", "index.ts"), "utf8").split("\n")) {
    const named = /^export (type )?\{ ([^}]*) \} from /.exec(line);
    if (named) {
      (named[1] ? types : values).push(...named[2]!.split(", "));
    }
    const namespace = /^export \* as (\S+) from /.exec(line);
    if (namespace) {
      values.push(namespace[1]!);
    }
  }
  return { values, types };
}

function typecheck(project: string) {
  return spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--noUnusedLocals",
      "--noUnusedParameters",
      "--verbatimModuleSyntax",
      "--isolatedModules",
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--lib", "es2023,dom",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      path.join(project, "stubs.d.ts"),
      path.join(project, "app.ts"),
      ...tsFiles(path.join(project, "gen")),
    ],
    { cwd: project, encoding: "utf8" },
  );
}

for (const spec of specs) {
  const fixture = spec.replace(/\.openapi\.yaml$/, "");
  test(`${fixture}: an app imports every export from the output root under each barrel setting`, () => {
    for (const { label, barrel, plugins } of thorough.has(fixture) ? settings : settings.slice(0, 2)) {
      const project = path.join(dir, `${fixture}-${label}`);
      generate(project, spec, barrel, plugins);
      let listed = project;
      if ((barrel as { type: string }).type !== "named") {
        listed = `${project}-named`;
        generate(listed, spec, { type: "named" }, plugins);
      }
      const { values, types } = rootNames(listed);
      assert.ok(values.length > 0, `${fixture} ${label}: the root barrel lists values`);
      if (label === "root-all" || label === "const-enums") {
        assert.match(readFileSync(path.join(project, "gen", "index.ts"), "utf8"), /^export \* from '\.\/types';$/m);
      }
      writeFileSync(
        path.join(project, "app.ts"),
        [
          values.length ? `import { ${values.join(", ")} } from "./gen";` : "",
          types.length ? `import type { ${types.join(", ")} } from "./gen";` : "",
          "import * as everything from \"./gen\";",
          "",
          values.length ? `export { ${values.join(", ")} };` : "",
          types.length ? `export type { ${types.join(", ")} };` : "",
          "export const keys = Object.keys(everything);",
          "",
        ].join("\n"),
      );
      const checked = typecheck(project);
      assert.equal(checked.stdout + checked.stderr, "", `${fixture} ${label}`);
      assert.equal(checked.status, 0);
    }
  });
}

test("tiny: the root barrel reports a name two plugins export and keeps the first", () => {
  const project = path.join(dir, "tiny-duplicates");
  const stderr = generate(project, "tiny.openapi.yaml", { type: "named" }, {});
  assert.match(stderr, /warning: `createPet` is exported by both factories\.ts and clients\/createPet\.ts, so barrels re-export the one from factories\.ts/);
  const root = readFileSync(path.join(project, "gen", "index.ts"), "utf8");
  assert.match(root, /^export \{ [^}]*\bcreatePet\b[^}]* \} from '\.\/factories';$/m);
  assert.doesNotMatch(root.split("\n").filter((line) => line.includes("./clients/index")).join("\n"), /\bcreatePet\b/);
});

test("without a root barrel no index.ts is written at the output root", () => {
  const project = path.join(dir, "no-root");
  generate(project, "tiny.openapi.yaml", false, {});
  assert.throws(() => readFileSync(path.join(project, "gen", "index.ts")));
  assert.match(readFileSync(path.join(project, "gen", "clients", "index.ts"), "utf8"), /^export \{ createPet \} from '\.\/createPet';$/m);
});
