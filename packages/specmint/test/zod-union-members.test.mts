import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const nullableSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    NA: { type: object, nullable: true, required: [a], properties: { a: { type: string } } }
    NB: { type: object, nullable: true, required: [b], properties: { b: { type: string } } }
    Plain: { type: object, required: [p], properties: { p: { type: string } } }
    Car: { type: object, required: [wheels], properties: { wheels: { type: integer } } }
    Bike: { type: object, required: [pedals], properties: { pedals: { type: boolean } } }
    Both: { allOf: [{ $ref: "#/components/schemas/NA" }, { $ref: "#/components/schemas/NB" }] }
    Named: { oneOf: [{ $ref: "#/components/schemas/Car" }, { $ref: "#/components/schemas/Both" }] }
    Inline: { oneOf: [{ $ref: "#/components/schemas/Car" }, { allOf: [{ $ref: "#/components/schemas/NA" }, { $ref: "#/components/schemas/NB" }] }] }
    Adjacent: { oneOf: [{ $ref: "#/components/schemas/Car" }, { allOf: [{ type: object, nullable: true, required: [c], properties: { c: { type: string } } }, { type: object, nullable: true, required: [d], properties: { d: { type: string } } }] }] }
    HalfAdjacent: { oneOf: [{ $ref: "#/components/schemas/Car" }, { allOf: [{ type: object, nullable: true, required: [c], properties: { c: { type: string } } }, { type: object, required: [d], properties: { d: { type: string } } }] }] }
    Half: { oneOf: [{ $ref: "#/components/schemas/Car" }, { allOf: [{ $ref: "#/components/schemas/NA" }, { $ref: "#/components/schemas/Plain" }] }] }
    Based: { allOf: [{ $ref: "#/components/schemas/Plain" }, { oneOf: [{ $ref: "#/components/schemas/Bike" }, { $ref: "#/components/schemas/Both" }] }] }
    Color: { type: string, enum: [red, green] }
    Maybe: { type: string, enum: [a, b], nullable: true }
    Shelf: { type: array, items: { oneOf: [{ $ref: "#/components/schemas/Shelf" }, { $ref: "#/components/schemas/Maybe" }] } }
    Alias: { $ref: "#/components/schemas/Maybe" }
    Holder:
      type: object
      required: [one, color]
      properties:
        one: { $ref: "#/components/schemas/Maybe" }
        color: { $ref: "#/components/schemas/Color" }
        alias: { $ref: "#/components/schemas/Alias" }
        list: { type: array, items: { $ref: "#/components/schemas/Maybe" } }
    Choice: { oneOf: [{ $ref: "#/components/schemas/Maybe" }, { type: integer }] }
    Counts: { type: object, required: [name], properties: { name: { type: string }, nickname: { type: string } }, additionalProperties: { type: integer } }
    Loose: { type: object, properties: { label: { type: string } }, additionalProperties: { type: string } }
    Keyed: { type: object, properties: { label: { $ref: "#/components/schemas/Maybe" } }, required: [label], additionalProperties: { $ref: "#/components/schemas/Car" } }
`;

const check = (zod: string, style: string) => `
import * as z from "${zod}";
import type { Adjacent, Based, Choice, Counts, Half, HalfAdjacent, Holder, Inline, Keyed, Loose, Named, Shelf } from "./gen/types.ts";
import { adjacentSchema, basedSchema, choiceSchema, countsSchema, halfAdjacentSchema, halfSchema, holderSchema, inlineSchema, keyedSchema, looseSchema, namedSchema, shelfSchema } from "./gen/zod.ts";

type Wire<T> = T extends string ? \`\${T}\` : T extends (infer U)[] ? Wire<U>[] : T extends object ? { [K in keyof T]: Wire<T[K]> } : T;
type IsNullable<T> = null extends T ? true : false;

export const named: [IsNullable<Named>, IsNullable<z.infer<typeof namedSchema>>] = [true, true];
export const inline: [IsNullable<Inline>, IsNullable<z.infer<typeof inlineSchema>>] = [true, true];
export const adjacent: [IsNullable<Adjacent>, IsNullable<z.infer<typeof adjacentSchema>>] = [true, true];
export const halfAdjacent: [IsNullable<HalfAdjacent>, IsNullable<z.infer<typeof halfAdjacentSchema>>] = [false, false];
export const half: [IsNullable<Half>, IsNullable<z.infer<typeof halfSchema>>] = [false, false];
export const based: [IsNullable<Based>, IsNullable<z.infer<typeof basedSchema>>] = [false, false];

declare const holder: z.infer<typeof holderSchema>;
declare const wireHolder: Wire<Holder>;
export const holderFromSchema: Wire<Holder> = holder;
export const holderToSchema: typeof holder = wireHolder;
declare const choice: z.infer<typeof choiceSchema>;
declare const wireChoice: Wire<Choice>;
export const choiceFromSchema: Wire<Choice> = choice;
export const choiceToSchema: typeof choice = wireChoice;
export const shelfNull: Shelf = [null, [null]];
export const shelfSchemaNull: z.infer<typeof shelfSchema> = [null, [null]];
${style === "enum" ? "" : `
declare const shelf: z.infer<typeof shelfSchema>;
declare const expectedShelf: Shelf;
export const shelfFromSchema: Shelf = shelf;
export const shelfToSchema: typeof shelf = expectedShelf;
`}
export const counts: Counts = { name: "n", other: 1 };
export const loose: Loose = {};
declare const countsValue: z.infer<typeof countsSchema>;
declare const looseValue: z.infer<typeof looseSchema>;
declare const keyedValue: z.infer<typeof keyedSchema>;
export const countsFromSchema: Wire<Counts> = countsValue;
export const looseFromSchema: Wire<Loose> = looseValue;
export const keyedFromSchema: Wire<Keyed> = keyedValue;
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-members-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), nullableSpec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

for (const importPath of ["zod", "zod/mini"]) {
  for (const style of ["asConst", "enum", "literal"]) {
    const label = `${importPath} and enum type ${style}`;
    const project = path.join(dir, `${importPath.replace("/", "-")}-${style}`);

    test(`types.ts, zod.ts and factories.ts agree under tsc --strict with ${label}`, () => {
      mkdirSync(project);
      writeFileSync(
        path.join(project, "specmint.config.json"),
        JSON.stringify({
          input: "../spec.yaml",
          output: { path: "gen", defaultBanner: false },
          plugins: { ts: { enum: { type: style } }, zod: { importPath }, faker: true },
        }),
      );
      const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
      assert.equal(generated.status, 0, generated.stderr);
      const files = ["types.ts", "zod.ts", "factories.ts"].map((file) => path.join("gen", file));
      for (const file of files) {
        const generatedFile = path.join(project, file);
        writeFileSync(generatedFile, readFileSync(generatedFile, "utf8").replace("// @ts-nocheck\n", ""));
      }
      writeFileSync(path.join(project, "check.mts"), check(importPath, style));
      const checked = spawnSync(
        tsc,
        ["--noEmit", "--strict", "--module", "nodenext", "--moduleResolution", "nodenext", "--target", "es2023", "--allowImportingTsExtensions", "--skipLibCheck", "--types", "", "--pretty", "false", "check.mts", ...files],
        { cwd: project, encoding: "utf8" },
      );
      assert.equal(checked.stdout + checked.stderr, "");
    });

    test(`a union member that is an allOf keeps the null its type allows with ${label}`, async () => {
      const schemas = await import(path.join(project, "gen", "zod.ts"));
      const accepts = (name: string, value: unknown) =>
        assert.equal(schemas[name].safeParse(value).success, true, `${name}: ${JSON.stringify(value)}`);
      const rejects = (name: string, value: unknown) =>
        assert.equal(schemas[name].safeParse(value).success, false, `${name}: ${JSON.stringify(value)}`);

      for (const name of ["namedSchema", "inlineSchema", "adjacentSchema"]) {
        accepts(name, null);
        accepts(name, { wheels: 4 });
        rejects(name, { wheels: 4, wings: 2 });
      }
      accepts("namedSchema", { a: "a", b: "b" });
      rejects("namedSchema", { a: "a", b: "b", wings: 2 });
      rejects("halfSchema", null);
      rejects("halfAdjacentSchema", null);
      rejects("basedSchema", null);
      accepts("basedSchema", { p: "p", a: "a", b: "b" });
      accepts("holderSchema", { one: null, color: "red", alias: null, list: [null] });
      accepts("countsSchema", { name: "n", other: 1 });
      rejects("countsSchema", { name: "n", other: "1" });
    });
  }
}
