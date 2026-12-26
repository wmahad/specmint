import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");
const fixture = path.join(packageDir, "..", "..", "crates", "specmint-core", "tests", "fixtures", "discriminators.openapi.yaml");

const mswStub = [
  "declare module 'msw' {",
  "  export type HttpHandler = object;",
  "  export type Info = { request: Request; params: Record<string, string> };",
  "  type Resolver = (info: Info) => Response | Promise<Response>;",
  "  export const http: { get(path: string, resolver: Resolver): HttpHandler; post(path: string, resolver: Resolver): HttpHandler };",
  "  export const HttpResponse: { json(body: unknown, init?: { status?: number }): Response };",
  "  export function delay(ms?: number): Promise<void>;",
  "}",
  "",
].join("\n");

const narrowing = (enumType: string) => `
import * as z from "zod";
import type { Bike, Car, Event, Payment, Pet, Shape } from "./gen/types";
import { carSchema, eventSchema, paymentSchema, petSchema, shapeSchema } from "./gen/zod";
import { createBike, createCar, createEvent, createPayment, createPet, createShape } from "./gen/factories";

function unreachable(value: never): never {
  throw new Error(String(value));
}

export function payment(value: Payment): string {
  switch (value.method) {
    case "card":
      return value.last4;
    case "wallet":
      return value.provider ?? "";
    default:
      return unreachable(value);
  }
}

export function pet(value: Pet): boolean | undefined {
  return value["pet-type"] === "Dog" ? value.bark : value.meow;
}

export function shape(value: Shape): number | undefined {
  switch (value.shape) {
    case "circle":
      return value.radius;
    case "square":
      return value.side;
    case "tri":
      return value.corners;
    default:
      return unreachable(value);
  }
}

export function event(value: Event): number {
  return value.type === "click" ? value.x : value.delta;
}

export const carKind: "car" = ({} as Car).kind;
export const bikeKind: "Bike" = ({} as Bike).kind;

type ZodPayment = z.infer<typeof paymentSchema>;
type ZodPet = z.infer<typeof petSchema>;
type ZodShape = z.infer<typeof shapeSchema>;
type ZodEvent = z.infer<typeof eventSchema>;
type ZodCar = z.infer<typeof carSchema>;

export function zodPayment(value: ZodPayment): string {
  switch (value.method) {
    case "card":
      return value.last4;
    case "wallet":
      return value.provider ?? "";
    default:
      return unreachable(value);
  }
}

export function zodPet(value: ZodPet): boolean | undefined {
  return value["pet-type"] === "Dog" ? value.bark : value.meow;
}

export function zodShape(value: ZodShape): number | undefined {
  switch (value.shape) {
    case "circle":
      return value.radius;
    case "square":
      return value.side;
    case "tri":
      return value.corners;
    default:
      return unreachable(value);
  }
}

export function zodEvent(value: ZodEvent): number {
  return value.type === "click" ? value.x : value.delta;
}

export const zodCarKind: "car" = ({} as ZodCar).kind;
export const paymentFromZod: Payment = {} as ZodPayment;
export const petFromZod: Pet = {} as ZodPet;
${enumType === "enum" ? "" : "export const shapeFromZod: Shape = {} as ZodShape;"}

export function made(): Array<string | number | boolean | undefined> {
  const madePayment = createPayment();
  const madeShape = createShape();
  const madeEvent = createEvent();
  return [
    madePayment.method === "card" ? madePayment.last4 : madePayment.provider,
    pet(createPet()),
    madeShape.shape === "tri" ? madeShape.corners : 0,
    madeEvent.type === "scroll" ? madeEvent.delta : madeEvent.x,
    createCar().kind,
    createBike().kind,
  ];
}
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-discriminators-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

const cases = [
  { mode: "preserve", enumType: "asConst" },
  { mode: "preserve", enumType: "enum" },
  { mode: "propagate", enumType: "asConst" },
];

for (const { mode, enumType } of cases) {
  const name = `${mode}-${enumType}`;
  const project = path.join(dir, name);

  test(`every plugin narrows on the discriminator under ${mode} with the ${enumType} enum style`, () => {
    mkdirSync(project);
    copyFileSync(fixture, path.join(project, "spec.yaml"));
    writeFileSync(path.join(project, "stubs.d.ts"), mswStub);
    writeFileSync(path.join(project, "narrowing.ts"), narrowing(enumType));
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        adapter: { discriminator: mode },
        plugins: { ts: { enum: { type: enumType } }, zod: true, faker: true, msw: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.match(generated.stderr, /discriminator mapping `ghost` points at `Ghost`, which is not a schema/);

    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        path.join(project, "stubs.d.ts"),
        path.join(project, "narrowing.ts"),
        ...["types", "zod", "factories", "handlers"].map((file) => path.join(project, "gen", `${file}.ts`)),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });

  test(`factories set the tag the zod schema reads under ${mode} with the ${enumType} enum style`, async () => {
    const factories = await import(path.join(project, "gen", "factories.ts"));
    const schemas = await import(path.join(project, "gen", "zod.ts"));
    const seen = new Set<string>();
    for (let run = 0; run < 60; run++) {
      const payment = schemas.paymentSchema.parse(factories.createPayment());
      seen.add(payment.method);
      assert.equal(payment.method === "card", "last4" in payment);
      const pet = schemas.petSchema.parse(factories.createPet());
      seen.add(pet["pet-type"]);
      assert.equal(pet["pet-type"] === "Dog", typeof pet.bark === "boolean");
      const shape = schemas.shapeSchema.parse(factories.createShape());
      seen.add(shape.shape);
      const event = schemas.eventSchema.parse(factories.createEvent());
      seen.add(event.type);
      assert.equal(event.type === "click", "x" in event);
      assert.equal(schemas.carSchema.parse(factories.createCar()).kind, "car");
      assert.equal(schemas.bikeSchema.parse(factories.createBike()).kind, "Bike");
    }
    assert.deepEqual(
      [...seen].sort(),
      ["Cat", "Dog", "card", "circle", "click", "scroll", "square", "tri", "wallet"],
    );
    assert.equal(schemas.paymentSchema.safeParse({ method: "card", provider: "x" }).success, false);
    assert.equal(schemas.carSchema.safeParse({ kind: "bus", seats: 2 }).success, false);
  });
}

const edgeFixture = path.join(path.dirname(fixture), "discriminator-edges.openapi.yaml");

const edgeNarrowing = `
import * as z from "zod";
import type { Creature, Fleet, Kennel, MappedLevel, Sedan, Signal, Van, Wild } from "./gen/types";
import { creatureSchema, fleetSchema, kennelSchema, mappedLevelSchema, sedanSchema, signalSchema, vanSchema, wildSchema } from "./gen/zod";
import { createCreature, createKennel, createVan, createFleet, createMappedLevel, createSedan, createSignal, createWild } from "./gen/factories";

function unreachable(value: never): never {
  throw new Error(String(value));
}

export function creature(value: Creature): number {
  switch (value.kind) {
    case "dog":
      return value.bark ? 1 : 0;
    case "cat":
      return value.meow ? 1 : 0;
    case "Bird":
      return value.wings;
    default:
      return unreachable(value);
  }
}

export function wild(value: Wild): number | string | undefined {
  switch (value.kind) {
    case "wolf":
      return value.howl ? 1 : 0;
    case "fox":
      return value.den;
    case "Hawk":
      return value.talons;
    default:
      return unreachable(value);
  }
}

export function mappedLevel(value: MappedLevel): boolean | undefined {
  return value.level === 1 ? value.low : value.high;
}

export function fleet(value: Fleet): number | undefined {
  switch (value.kind) {
    case "truck":
      return value.load;
    case "Car":
      return value.seats;
    case "Sedan":
      return "trunk" in value ? value.trunk : undefined;
    default:
      return unreachable(value);
  }
}

export function signal(value: Signal): number | string | undefined {
  switch (value.kind) {
    case "burst":
      return value.power;
    case "steady":
      return value.amount;
    case "Ping":
      return value.echo;
    default:
      return unreachable(value);
  }
}

export const sedanKind: "Sedan" = ({} as Sedan).kind;
export const vanKind: "Van" = ({} as Van).kind;
export const puppy: Kennel = { kind: "Puppy" };
export const zodPuppy: z.infer<typeof kennelSchema> = { kind: "Puppy" };
export const zodVanKind: "Van" = ({} as z.infer<typeof vanSchema>).kind;

type ZodCreature = z.infer<typeof creatureSchema>;
type ZodMappedLevel = z.infer<typeof mappedLevelSchema>;
type ZodSignal = z.infer<typeof signalSchema>;
type ZodSedan = z.infer<typeof sedanSchema>;

export function zodCreature(value: ZodCreature): number {
  switch (value.kind) {
    case "dog":
      return value.bark ? 1 : 0;
    case "cat":
      return value.meow ? 1 : 0;
    case "Bird":
      return value.wings;
    default:
      return unreachable(value);
  }
}

export function zodMappedLevel(value: ZodMappedLevel): boolean | undefined {
  return value.level === 1 ? value.low : value.high;
}

export function zodSignal(value: ZodSignal): number | string | undefined {
  if (value.kind === "steady") return value.amount;
  if (value.kind === "Ping") return value.echo;
  return value.power;
}

export const zodSedanKind: "Sedan" = ({} as ZodSedan).kind;
export const creatureFromZod: Creature = {} as ZodCreature;

export function made(): unknown[] {
  return [createKennel(), createVan(), createCreature(), createWild(), createMappedLevel(), createFleet(), createSignal(), createSedan()];
}
`;

const tscStrict = (project: string, files: string[]) =>
  spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      ...files,
    ],
    { cwd: project, encoding: "utf8" },
  );

for (const mode of ["preserve", "propagate"]) {
  const project = path.join(dir, `edges-${mode}`);

  test(`nested unions, grandchildren, allOf beside properties and inline members narrow in every plugin under ${mode}`, () => {
    mkdirSync(project);
    copyFileSync(edgeFixture, path.join(project, "spec.yaml"));
    writeFileSync(path.join(project, "narrowing.ts"), edgeNarrowing);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        adapter: { discriminator: mode },
        plugins: { ts: true, zod: true, faker: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    assert.match(generated.stderr, /`HighLevel` has no mapping entry/);
    assert.match(generated.stderr, /`Both` inherits the discriminator property `k`/);
    assert.match(generated.stderr, /the tag is ambiguous/);
    assert.match(generated.stderr, /`Gadget` is itself a union/);

    const checked = tscStrict(project, [
      path.join(project, "narrowing.ts"),
      ...["types", "zod", "factories"].map((file) => path.join(project, "gen", `${file}.ts`)),
    ]);
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });

  test(`factories build values the zod schemas accept for nested, grandchild and inline members under ${mode}`, async () => {
    const factories = await import(path.join(project, "gen", "factories.ts"));
    const schemas = await import(path.join(project, "gen", "zod.ts"));
    const seen = new Set<string>();
    for (let run = 0; run < 60; run++) {
      seen.add(schemas.creatureSchema.parse(factories.createCreature()).kind);
      seen.add(schemas.wildSchema.parse(factories.createWild()).kind);
      seen.add(schemas.fleetSchema.parse(factories.createFleet()).kind);
      seen.add(schemas.signalSchema.parse(factories.createSignal()).kind);
      seen.add(schemas.kennelSchema.parse(factories.createKennel()).kind);
      assert.equal(schemas.vanSchema.parse(factories.createVan()).kind, "Van");
      assert.equal(schemas.sedanSchema.parse(factories.createSedan()).kind, "Sedan");
      assert.ok([1, 2].includes(schemas.mappedLevelSchema.parse(factories.createMappedLevel()).level));
    }
    assert.deepEqual(
      [...seen].sort(),
      ["Bird", "Car", "Hawk", "Hound", "Ping", "Puppy", "Sedan", "Tabby", "burst", "cat", "dog", "fox", "steady", "truck", "wolf"],
    );
  });
}

const miniSpec = `
openapi: 3.0.3
info: { title: mini, version: "1" }
paths: {}
components:
  schemas:
    Payment:
      oneOf:
        - $ref: "#/components/schemas/CardPayment"
        - $ref: "#/components/schemas/WalletPayment"
      discriminator:
        propertyName: method
        mapping:
          card: "#/components/schemas/CardPayment"
          wallet: "#/components/schemas/WalletPayment"
    CardPayment:
      type: object
      required: [method, last4]
      properties:
        method: { type: string }
        last4: { type: string }
    WalletPayment:
      type: object
      required: [method, provider]
      properties:
        method: { type: string }
        provider: { type: string }
`;

for (const mode of ["preserve", "propagate"]) {
  test(`a zod/mini discriminated union type-checks and narrows under ${mode}`, () => {
    const project = path.join(dir, `mini-${mode}`);
    mkdirSync(project);
    writeFileSync(path.join(project, "spec.yaml"), miniSpec);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        adapter: { discriminator: mode },
        plugins: { zod: { importPath: "zod/mini" } },
      }),
    );
    writeFileSync(
      path.join(project, "narrowing.ts"),
      `
import * as z from "zod/mini";
import { paymentSchema } from "./gen/zod";

function unreachable(value: never): never {
  throw new Error(String(value));
}

export function payment(value: z.infer<typeof paymentSchema>): string {
  switch (value.method) {
    case "card":
      return value.last4;
    case "wallet":
      return value.provider;
    default:
      return unreachable(value);
  }
}
`,
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    const checked = tscStrict(project, [path.join(project, "narrowing.ts"), path.join(project, "gen", "zod.ts")]);
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}
