import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const ref = (name: string) => `{ $ref: "#/components/schemas/${name}" }`;

const objectA = "{ type: object, properties: { a: { type: string } } }";
const pet = { id: 1 };
const named = { id: 1, name: "x" };
const cases: [name: string, schema: string, type: string, accepted: unknown[], rejected: unknown[]][] = [
  ["InlineReq", `{ allOf: [ ${objectA}, { required: [a] } ] }`, "{ a: string; }", [{ a: "x" }], [{}, "x"]],
  ["OwnReq", "{ type: object, properties: { a: { type: string } }, allOf: [ { required: [a] } ] }", "{ a: string; }", [{ a: "x" }], [{}]],
  ["RefReq", `{ allOf: [ ${ref("Pet")}, { required: [name] } ] }`, "Pet & { name: string; }", [named], [pet]],
  ["RefRefReq", `{ allOf: [ ${ref("Pet")}, ${ref("Req")} ] }`, "Pet & { name: string; }", [named], [pet]],
  ["DeepReq", `{ allOf: [ ${ref("RefReq")}, { required: [kind, name] } ] }`, "RefReq & { kind: string; }", [{ ...named, kind: "k" }], [named]],
  ["KnownReq", `{ allOf: [ ${ref("Pet")}, { required: [id] } ] }`, "Pet", [pet], [{}]],
  ["FullTree", `{ allOf: [ ${ref("Tree")}, { required: [kids] } ] }`, "Tree & { kids: Tree[]; }", [{ kids: [{}] }], [{}]],
  ["ExtraReq", `{ allOf: [ ${objectA}, { required: [a], additionalProperties: { type: string } } ] }`, "{ a: string; [key: string]: string; }", [{ a: "x", b: "y" }], [{}, { a: "x", b: 1 }]],
  ["RefExtra", `{ allOf: [ ${ref("Cat")}, ${ref("Texts")} ] }`, "Cat & Texts", [{ b: "x" }], [{ b: 1 }]],
  ["NestedReq", `{ allOf: [ ${ref("Pet")}, { allOf: [ { required: [name] }, { description: d } ] } ] }`, "Pet & { name: string; [key: string]: unknown; }", [named], [pet]],
  ["NullReq", `{ allOf: [ ${ref("NullPet")}, { required: [name] } ] }`, "NullPet & { name: string; } | null", [null, named], [pet]],
  ["NullRefReq", `{ allOf: [ ${ref("NullPet")}, ${ref("Req")} ] }`, "NullPet & { name: string; } | null", [null, named], [pet]],
  ["NullInlineReq", `{ allOf: [ { type: object, nullable: true, properties: { a: { type: string } } }, { required: [a] } ] }`, "{ a: string; } | null", [null, { a: "x" }], [{}]],
  ["NullChainReq", `{ allOf: [ ${ref("NullReq")}, { description: d }, { required: [kind] } ] }`, "NullReq & { kind: string; } | null", [null, { ...named, kind: "k" }], [named, pet]],
  ["NullExtra", `{ allOf: [ ${ref("NullCat")}, ${ref("Texts")} ] }`, "NullCat & Texts | null", [null, { b: "x" }], [{ b: 1 }]],
  ["NullUnionExtra", `{ allOf: [ ${ref("NullCatOrPet")}, { additionalProperties: true } ] }`, "NullCatOrPet & unknown | null", [null, { b: "x" }], ["x"]],
  ["NullMixedReq", `{ allOf: [ ${ref("NullPetOrText")}, { required: [name] } ] }`, "NullPet & { name: string; } | null | string", [null, "x", named], [pet]],
  ["NullText", `{ allOf: [ { type: string, nullable: true }, { required: [a] } ] }`, "string | null", [null, "x"], [{}]],
  ["HalfNullReq", `{ allOf: [ ${ref("NullPet")}, ${ref("Cat")}, { required: [name] } ] }`, "NullPet & Cat & { name: string; }", [named], [null, pet]],
  ["TypedNullReq", `{ type: object, allOf: [ ${ref("NullPet")}, { required: [name] } ] }`, "NullPet & { name: string; }", [named], [null, pet]],
  ["TextReq", "{ allOf: [ { type: string, minLength: 2 }, { required: [a] } ] }", "string", ["xx"], ["x", {}]],
  ["TextRefReq", `{ allOf: [ { type: string }, ${ref("Req")} ] }`, "string", ["x"], [{}]],
  ["IntegerExtra", "{ allOf: [ { additionalProperties: { type: string } }, { type: integer } ] }", "number", [1], [{}]],
  ["BesideExtra", "{ type: integer, allOf: [ { additionalProperties: true } ] }", "number", [1], [{}]],
  ["TextEither", "{ allOf: [ { type: string }, { anyOf: [ { required: [a] }, { required: [b] } ] } ] }", "string", ["x"], [{}]],
  ["TextNested", "{ allOf: [ { allOf: [ { type: string }, { required: [a] } ] }, { minLength: 2 } ] }", "string", ["xx"], ["x"]],
  ["ListReq", "{ allOf: [ { type: array, items: { type: string } }, { required: [a] } ] }", "string[]", [["x"]], [{}, [1]]],
  ["EnumReq", "{ allOf: [ { type: string, enum: [x, y] }, { required: [a] } ] }", "'x' | 'y'", ["x"], ["z", {}]],
  ["UnionReq", `{ allOf: [ { oneOf: [ { type: string }, ${objectA} ] }, { required: [a] } ] }`, "string | { a: string; }", ["x", { a: "x" }], [{}]],
  ["UnionRefReq", `{ allOf: [ ${ref("PetOrText")}, { required: [name] } ] }`, "Pet & { name: string; } | string", ["x", named], [pet]],
  ["UnionExtra", `{ allOf: [ { anyOf: [ { type: integer }, { type: object } ] }, { additionalProperties: { type: string } } ] }`, "number | unknown", [1, { a: "x" }], ["x", { a: 1 }]],
  ["UnionDescribed", `{ properties: { id: { type: integer } }, required: [id], oneOf: [ { allOf: [ ${ref("PetOrText")}, { description: d } ] }, { type: integer } ] }`, "Pet & { id: number; } | string | number", [pet, "x", 1], [{}]],
  ["Beside", `{ allOf: [ ${ref("Pet")} ], required: [name] }`, "Pet & { name: string; }", [named], [pet]],
  ["BesideOwn", `{ allOf: [ ${ref("Pet")} ], required: [name], properties: { b: { type: string } } }`, "Pet & { b?: string; name: string; }", [named], [pet]],
  ["BesideUnion", `{ allOf: [ ${ref("PetOrText")} ], required: [name] }`, "Pet & { name: string; } | string", ["x", named], [pet]],
  ["BesideNull", `{ nullable: true, allOf: [ ${ref("Pet")} ], required: [name] }`, "Pet & { name: string; } | null", [named, null], [pet]],
  ["BesideNullRef", `{ allOf: [ ${ref("NullPet")} ], required: [name] }`, "NullPet & { name: string; } | null", [named, null], [pet]],
  ["BesideText", "{ allOf: [ { type: string } ], required: [name] }", "string", ["x"], [{}]],
  ["Member", `{ allOf: [ ${ref("Pet")}, { type: object, required: [name], properties: { b: { type: string } } } ] }`, "Pet & { b?: string; name: string; }", [named], [pet]],
  ["MemberFirst", `{ allOf: [ { type: object, required: [name], properties: { b: { type: string } } }, ${ref("PetAlias")} ] }`, "{ b?: string; name: string; } & PetAlias", [named], [pet]],
  ["MemberOnly", `{ allOf: [ ${ref("Pet")}, { type: object, required: [name] } ] }`, "Pet & { name: string; }", [named], [pet]],
  ["MemberRef", `{ allOf: [ ${ref("Pet")}, ${ref("NeedsName")} ] }`, "Pet & NeedsName & { name: string; }", [named], [pet]],
  ["MemberNested", `{ allOf: [ { allOf: [ ${ref("PetAlias")}, { description: d } ] }, { allOf: [ ${ref("NeedsName")}, { type: object, properties: { c: { type: string } } } ] } ] }`, "PetAlias & (NeedsName & { c?: string; }) & { name: string; }", [named], [pet]],
  ["MemberWrapped", `{ allOf: [ ${ref("Pet")}, { allOf: [ { type: object, required: [name] } ] } ] }`, "Pet & { name: string; }", [named], [pet]],
  ["MemberMore", `{ allOf: [ ${ref("Member")}, { type: object, required: [name, kind] } ] }`, "Member & { kind: string; }", [{ ...named, kind: "k" }], [named, { ...pet, kind: "k" }]],
  ["MemberTwice", `{ allOf: [ ${ref("Pet")}, { type: object, required: [name] }, { required: [name] } ], required: [name] }`, "Pet & { name: string; }", [named], [pet]],
  ["MemberFar", `{ allOf: [ ${objectA}, ${ref("Cat")}, { type: object, required: [a], properties: { c: { type: string } } } ] }`, "{ a: string; } & Cat & { c?: string; }", [{ a: "x" }], [{}]],
  ["MemberNowhere", `{ allOf: [ ${ref("Pet")}, { type: object, required: [zzz], properties: { b: { type: string } } } ] }`, "Pet & { b?: string; }", [pet], [{}]],
  ["MemberTree", `{ allOf: [ ${ref("Tree")}, { type: object, required: [kids] } ] }`, "Tree & { kids: Tree[]; }", [{ kids: [{}] }], [{}]],
  ["MemberFlags", `{ allOf: [ ${ref("Flags")}, { type: object, required: [n, d] } ] }`, "Flags & { n: string | null; d: number; }", [{ n: null, d: 1 }], [{ n: null }, { d: 1 }]],
  ["Lion", `{ allOf: [ ${ref("Animal")}, { type: object, required: [kind, name] } ] }`, "Animal & { name: string; kind: 'Lion'; }", [{ kind: "Lion", name: "x" }], [{ kind: "Lion" }, { kind: "Pet", name: "x" }, { name: "x" }]],
  ["Lions", `{ type: array, minItems: 1, items: { allOf: [ ${ref("Lion")}, { type: object, required: [kind] } ] } }`, "(Lion & unknown)[]", [[{ kind: "Lion", name: "x" }]], [[{ name: "x" }]]],
  ["MemberNull", `{ allOf: [ ${ref("NullPet")}, { type: object, required: [name] } ] }`, "NullPet & { name: string; }", [named], [null, pet]],
  ["MemberLoop", `{ type: object, properties: { next: { allOf: [ ${ref("MemberLoop")} ], required: [next] } } }`, "{ next?: MemberLoop & { next: MemberLoop & { next: MemberLoop; }; }; }", [{}], [{ next: {} }]],
  ["TypedText", "{ type: string, required: [a] }", "string", ["x"], [{}]],
  ["TypedInteger", "{ type: integer, minLength: 2, maximum: 5 }", "number", [3], [6, "xx"]],
  ["TypedList", "{ type: array, items: { type: string }, additionalProperties: false }", "string[]", [["x"]], [{}]],
  ["TypedObject", "{ type: object, properties: { a: { type: string } }, minimum: 3 }", "{ a?: string; }", [{}], [3]],
];
const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    post:
      operationId: addPet
      requestBody: { required: true, content: { application/json: { schema: { allOf: [ ${ref("Pet")}, { required: [name] } ] } } } }
      responses: { "200": { description: ok, content: { application/json: { schema: { allOf: [ { type: string }, { required: [a] } ] } } } } }
  /named:
    post:
      operationId: addNamed
      requestBody: { required: true, content: { application/json: { schema: { allOf: [ ${ref("Pet")}, { type: object, required: [name] } ] } } } }
      responses: { "204": { description: ok } }
  /drafts:
    post:
      operationId: addDraft
      requestBody: { required: true, content: { application/json: { schema: { allOf: [ ${ref("NullPet")}, { required: [name] } ] } } } }
      responses: { "204": { description: ok } }
components:
  schemas:
    Pet: { type: object, required: [id], properties: { id: { type: integer }, name: { type: string, description: The name }, kind: { type: string } } }
    Req: { required: [name] }
    Tree: { type: object, properties: { kids: { type: array, items: ${ref("Tree")} } } }
    Cat: { type: object, properties: { b: { type: string } } }
    Texts: { additionalProperties: { type: string } }
    NullPet: { type: object, nullable: true, properties: { id: { type: integer }, name: { type: string }, kind: { type: string } } }
    NullCat: { type: object, nullable: true, properties: { b: { type: string } } }
    NullCatOrPet: { nullable: true, anyOf: [ ${ref("Cat")}, ${ref("Pet")} ] }
    NullPetOrText: { oneOf: [ ${ref("NullPet")}, { type: string } ] }
    PetAlias: ${ref("Pet")}
    NeedsName: { type: object, required: [name], properties: { b: { type: string } } }
    Flags: { type: object, properties: { n: { type: string, nullable: true }, d: { type: integer, default: 3 } } }
    Animal: { type: object, discriminator: { propertyName: kind }, properties: { kind: { type: string }, name: { type: string } } }
    PetOrText: { oneOf: [ ${ref("Pet")}, { type: string } ] }
${cases.map(([name, schema]) => `    ${name}: ${schema}`).join("\n")}
`;
const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-object-limits-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "package.json"), '{"type":"module"}');
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "junction");

for (const mini of [false, true]) {
  test(`keywords for objects apply only to objects, in types, ${mini ? "zod/mini" : "zod"} schemas and factories`, async () => {
    const root = path.join(dir, mini ? "mini" : "zod");
    mkdirSync(root);
    writeFileSync(path.join(root, "spec.yaml"), spec);
    writeFileSync(
      path.join(root, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
        plugins: { ts: { enum: { type: "literal" } }, zod: { mini }, faker: true, client: { validator: "zod" } },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.doesNotMatch(generated.stderr, /no generated value fits|cannot be written into/);
    const checked = spawnSync(
      tsc,
      ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions", "--verbatimModuleSyntax", "--skipLibCheck", "--types", "", "--pretty", "false", "gen/types.ts", "gen/zod.ts", "gen/factories.ts"],
      { cwd: root, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    const types = readFileSync(path.join(root, "gen", "types.ts"), "utf8").replace(/\s+/g, " ");
    const schemas = await import(pathToFileURL(path.join(root, "gen", "zod.ts")).href);
    const factories = await import(pathToFileURL(path.join(root, "gen", "factories.ts")).href);
    const failures: string[] = [];
    for (const [name, , type, accepted, rejected] of cases) {
      if (!types.includes(`export type ${name} = ${type};`)) failures.push(`${name}: ${types.match(new RegExp(`export type ${name} = .*?(?=export|$)`))?.[0]}`);
      const accepts = (value: unknown) => schemas[`${name[0]?.toLowerCase()}${name.slice(1)}Schema`].safeParse(value).success;
      for (const value of accepted) if (!accepts(value)) failures.push(`${name} rejects ${JSON.stringify(value)}`);
      for (const value of rejected) if (accepts(value)) failures.push(`${name} accepts ${JSON.stringify(value)}`);
      for (let run = 0; run < 5; run += 1) {
        const value = factories[`create${name}`]();
        if (!accepts(value)) failures.push(`${name} rejects its factory's ${JSON.stringify(value)}`);
      }
    }
    assert.deepEqual(failures, []);
    for (const [value, accepted] of [[null, true], [named, true], [pet, false]] as const) {
      assert.equal(schemas.addDraftBodySchema.safeParse(value).success, accepted, JSON.stringify(value));
    }
    assert.deepEqual([named, pet].map((value) => schemas.addNamedBodySchema.safeParse(value).success), [true, false]);
    const operation = Object.fromEntries(Object.entries(schemas).filter(([name]) => name.startsWith("addPet"))) as Record<string, { safeParse: (value: unknown) => { success: boolean } }>;
    const accepting = (value: unknown) => Object.keys(operation).filter((name) => operation[name]?.safeParse(value).success);
    assert.notDeepEqual(accepting(named), [], Object.keys(operation).join());
    assert.deepEqual(accepting(pet), []);
    assert.notDeepEqual(accepting("x"), []);
  });
}

test("a name that only some members of a union declare is noted", () => {
  const root = path.join(dir, "noted");
  mkdirSync(root);
  writeFileSync(
    path.join(root, "spec.yaml"),
    `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Either: { allOf: [ { oneOf: [ ${objectA}, { type: object, properties: { b: { type: string } } } ] }, { required: [a] } ] }
    Nested: { allOf: [ { oneOf: [ { type: string }, { type: object, allOf: [ { oneOf: [ { properties: { a: { type: string } } }, { type: object } ] } ] } ] }, { required: [a] } ] }
`,
  );
  writeFileSync(path.join(root, "specmint.config.json"), JSON.stringify({ input: "spec.yaml", output: { path: "gen" }, plugins: { ts: true } }));
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  for (const name of ["Either", "Nested"]) {
    assert.match(generated.stderr, new RegExp(`\`required\` narrows an allOf member .* \\(at components\\.schemas\\.${name}\\.allOf\\[1\\]\\)`));
  }
});

test("a 3.1 type list with null keeps null through a member without a type", async () => {
  const root = path.join(dir, "list");
  mkdirSync(root);
  writeFileSync(
    path.join(root, "spec.yaml"),
    `
openapi: 3.1.0
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Draft: { type: [object, "null"], properties: { name: { type: string } } }
    Named: { allOf: [ ${ref("Draft")}, { required: [name] } ] }
`,
  );
  writeFileSync(path.join(root, "specmint.config.json"), JSON.stringify({ input: "spec.yaml", output: { path: "gen", extension: { ".ts": ".ts" } }, plugins: { ts: true, zod: true } }));
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: root, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  assert.match(readFileSync(path.join(root, "gen", "types.ts"), "utf8").replace(/\s+/g, " "), /export type Named = Draft & \{ name: string; \} \| null;/);
  const { namedSchema } = await import(pathToFileURL(path.join(root, "gen", "zod.ts")).href);
  assert.deepEqual([null, { name: "x" }, {}].map((value) => namedSchema.safeParse(value).success), [true, true, false]);
});
