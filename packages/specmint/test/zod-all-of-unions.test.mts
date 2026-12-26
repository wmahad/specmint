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

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    VBase:
      type: object
      required: [id]
      properties:
        id: { type: string }
    Extra:
      type: object
      required: [note]
      properties:
        note: { type: string }
    Car:
      type: object
      required: [wheels]
      properties:
        wheels: { type: integer }
    Bike:
      type: object
      required: [pedals]
      properties:
        pedals: { type: boolean }
    Truck:
      type: object
      required: [wheels, axles]
      properties:
        wheels: { type: integer }
        axles: { type: integer }
    Boat:
      type: object
      required: [sails]
      properties:
        sails: { type: integer }
    Ride:
      oneOf:
        - $ref: "#/components/schemas/Car"
        - $ref: "#/components/schemas/Bike"
    Vehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
    TruckVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Truck"
    AnyVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - anyOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
    InlineVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - type: object
              required: [wheels]
              properties:
                wheels: { type: integer }
            - $ref: "#/components/schemas/Bike"
    RefVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - $ref: "#/components/schemas/Ride"
    NestedVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - allOf:
            - $ref: "#/components/schemas/Extra"
            - oneOf:
                - $ref: "#/components/schemas/Car"
                - oneOf:
                    - $ref: "#/components/schemas/Truck"
                    - $ref: "#/components/schemas/Boat"
    TaggedCar:
      type: object
      required: [kind, wheels]
      properties:
        kind: { type: string, enum: [car] }
        wheels: { type: integer }
    TaggedBike:
      type: object
      required: [kind, pedals]
      properties:
        kind: { type: string, enum: [bike] }
        pedals: { type: boolean }
    DiscriminatedVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/TaggedCar"
            - $ref: "#/components/schemas/TaggedBike"
          discriminator: { propertyName: kind }
    MappedVehicle:
      allOf:
        - $ref: "#/components/schemas/VBase"
        - oneOf:
            - $ref: "#/components/schemas/Car"
            - $ref: "#/components/schemas/Bike"
            - type: object
              required: [sails]
              properties:
                sails: { type: integer }
          discriminator: { propertyName: kind }
`;

const check = (zod: string) => `
import * as z from "${zod}";
import type { AnyVehicle, DiscriminatedVehicle, MappedVehicle, NestedVehicle, TruckVehicle, Vehicle } from "./gen/types.ts";
import { anyVehicleSchema, discriminatedVehicleSchema, mappedVehicleSchema, nestedVehicleSchema, truckVehicleSchema, vehicleSchema } from "./gen/zod.ts";

declare const vehicle: z.infer<typeof vehicleSchema>;
declare const truckVehicle: z.infer<typeof truckVehicleSchema>;
declare const expectedTruckVehicle: TruckVehicle;
declare const anyVehicle: z.infer<typeof anyVehicleSchema>;
declare const nested: z.infer<typeof nestedVehicleSchema>;
declare const discriminated: z.infer<typeof discriminatedVehicleSchema>;
declare const mapped: z.infer<typeof mappedVehicleSchema>;
declare const expectedVehicle: Vehicle;
declare const expectedNested: NestedVehicle;
declare const expectedDiscriminated: DiscriminatedVehicle;

export const vehicleFromSchema: Vehicle = vehicle;
export const vehicleToSchema: typeof vehicle = expectedVehicle;
export const truckVehicleFromSchema: TruckVehicle = truckVehicle;
export const truckVehicleToSchema: typeof truckVehicle = expectedTruckVehicle;
export const anyVehicleFromSchema: AnyVehicle = anyVehicle;
export const nestedFromSchema: NestedVehicle = nested;
export const nestedToSchema: typeof nested = expectedNested;
export const discriminatedFromSchema: DiscriminatedVehicle = discriminated;
export const discriminatedToSchema: typeof discriminated = expectedDiscriminated;
export const mappedFromSchema: MappedVehicle = mapped;
// @ts-expect-error
export const noBase: typeof vehicle = { wheels: 4 };
`;

type Schema = { safeParse(value: unknown): { success: boolean; error?: unknown } };

const accepts = (schema: Schema, value: unknown) => {
  const result = schema.safeParse(value);
  assert.equal(result.success, true, `${JSON.stringify(value)}: ${String(result.error)}`);
};

const rejects = (schema: Schema, value: unknown) => {
  assert.equal(schema.safeParse(value).success, false, JSON.stringify(value));
};

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-zod-all-of-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

for (const importPath of ["zod", "zod/mini"]) {
  const project = path.join(dir, importPath.replace("/", "-"));

  test(`a union inside an allOf type-checks against the ts intersection under tsc --strict with ${importPath}`, () => {
    mkdirSync(project);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "../spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: true, zod: { importPath } },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    for (const file of ["types.ts", "zod.ts"]) {
      const generatedFile = path.join(project, "gen", file);
      writeFileSync(generatedFile, readFileSync(generatedFile, "utf8").replace("// @ts-nocheck\n", ""));
    }
    writeFileSync(path.join(project, "check.mts"), check(importPath));
    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "nodenext",
        "--moduleResolution", "nodenext",
        "--target", "es2023",
        "--allowImportingTsExtensions",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        "check.mts",
        path.join("gen", "types.ts"),
        path.join("gen", "zod.ts"),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });

  test(`a union inside an allOf accepts the base's keys and rejects invalid payloads with ${importPath}`, async () => {
    const schemas = await import(path.join(project, "gen", "zod.ts"));

    for (const name of ["vehicleSchema", "inlineVehicleSchema", "refVehicleSchema"]) {
      const schema = schemas[name];
      accepts(schema, { id: "v1", wheels: 4 });
      accepts(schema, { id: "v2", pedals: true });
      rejects(schema, { wheels: 4 });
      rejects(schema, { id: "v3", wheels: "four" });
      rejects(schema, { id: "v4", wheels: 4, pedals: true });
      rejects(schema, { id: "v5", wings: 2 });
    }

    accepts(schemas.truckVehicleSchema, { id: "t1", wheels: 4 });
    accepts(schemas.truckVehicleSchema, { id: "t2", wheels: 6, axles: 3 });
    rejects(schemas.truckVehicleSchema, { wheels: 6, axles: 3 });
    rejects(schemas.truckVehicleSchema, { id: "t3", wheels: 6, axles: 3, sails: 1 });

    accepts(schemas.anyVehicleSchema, { id: "v1", wheels: 4 });
    accepts(schemas.anyVehicleSchema, { id: "v2", wheels: 4, pedals: true });
    rejects(schemas.anyVehicleSchema, { id: "v3" });

    accepts(schemas.nestedVehicleSchema, { id: "v1", note: "n", wheels: 4 });
    accepts(schemas.nestedVehicleSchema, { id: "v2", note: "n", sails: 2 });
    rejects(schemas.nestedVehicleSchema, { id: "v3", sails: 2 });
    accepts(schemas.nestedVehicleSchema, { id: "v4", note: "n", wheels: 6, axles: 3 });
    rejects(schemas.nestedVehicleSchema, { id: "v5", note: "n", wheels: 6, axles: 3, sails: 2 });

    accepts(schemas.discriminatedVehicleSchema, { id: "v1", kind: "car", wheels: 4 });
    accepts(schemas.discriminatedVehicleSchema, { id: "v2", kind: "bike", pedals: false });
    rejects(schemas.discriminatedVehicleSchema, { id: "v3", kind: "bike", wheels: 4 });
    rejects(schemas.discriminatedVehicleSchema, { kind: "car", wheels: 4 });

    accepts(schemas.mappedVehicleSchema, { id: "v1", kind: "Car", wheels: 4 });
    accepts(schemas.mappedVehicleSchema, { id: "v2", sails: 2 });
    rejects(schemas.mappedVehicleSchema, { id: "v3", kind: "Bike", wheels: 4 });
    rejects(schemas.mappedVehicleSchema, { id: "v4", wheels: 4 });
  });
}
