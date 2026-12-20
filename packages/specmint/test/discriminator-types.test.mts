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
