import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const spec = `openapi: 3.0.3
info: { title: inline enums, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                type: object
                properties:
                  kind: { type: string, enum: [cat, dog] }
                  tags:
                    type: array
                    items: { type: string, enum: [small, large] }
        "201":
          description: nested
          content:
            application/json:
              schema:
                type: object
                properties:
                  a:
                    type: object
                    properties:
                      b:
                        type: object
                        properties:
                          status: { type: string, enum: [open, closed] }
                  maybe: { type: string, nullable: true, enum: [yes, no] }
        "202":
          description: union
          content:
            application/json:
              schema:
                oneOf:
                  - type: object
                    properties:
                      level: { type: string, enum: [low, high] }
                  - type: object
                    properties:
                      list:
                        type: array
                        items: { type: string, enum: [x, y] }
                  - type: object
                    properties:
                      note: { type: string }
        "400":
          description: bad request
          content:
            application/json:
              schema:
                type: object
                required: [error_code]
                properties:
                  error_code: { type: string, enum: [invalid_input, not_found] }
                  detail: { type: string }
  /people:
    get:
      operationId: listPeople
      responses:
        "200":
          description: a page of people
          content:
            application/json:
              schema:
                $ref: "#/components/schemas/PersonPage"
components:
  schemas:
    Person:
      type: object
      properties:
        firstName: { type: string }
        lastName: { type: string }
        email_address: { type: string }
        rating: { type: integer, minimum: 1, maximum: 5 }
    PersonPage:
      type: object
      required: [results, _meta]
      properties:
        results: { type: array, items: { $ref: "#/components/schemas/Person" } }
        _meta:
          type: object
          required: [pagination]
          properties:
            pagination:
              type: object
              required: [count, page, pages, page_size]
              properties:
                count: { type: integer }
                page: { type: integer }
                pages: { type: integer }
                page_size: { type: integer }
    PersonList:
      type: object
      required: [items, total, per_page, total_pages]
      properties:
        items: { type: array, items: { $ref: "#/components/schemas/Person" } }
        total: { type: integer }
        per_page: { type: integer }
        total_pages: { type: integer }
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-generated-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

for (const style of ["asConst", "enum", "literal"]) {
  test(`factories for inline enums pass tsc --strict under the ${style} enum style`, () => {
    const project = path.join(dir, style);
    mkdirSync(project);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "../spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: { enum: { type: style } }, faker: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);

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
        path.join(project, "gen", "types.ts"),
        path.join(project, "gen", "factories.ts"),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}

test("a paginated list factory counts its own items and keeps the counts a caller sets", async () => {
  const project = path.join(dir, "asConst");
  const factories = await import(path.join(project, "gen", "factories.ts"));
  const page = factories.createPersonPage();
  assert.equal(page._meta.pagination.count, page.results.length);
  assert.equal(page._meta.pagination.page, 1);
  assert.equal(page._meta.pagination.pages, 1);
  const two = factories.createPersonPage({ results: [factories.createPerson(), factories.createPerson()] });
  assert.equal(two._meta.pagination.count, 2);
  const fixed = factories.createPersonPage({ _meta: { pagination: { count: 40, page: 3, pages: 0, page_size: 10 } } });
  assert.deepEqual(fixed._meta.pagination, { count: 40, page: 3, pages: 0, page_size: 10 });
  const list = factories.createPersonList({ total: 40, per_page: 10 });
  assert.equal(list.total_pages, 4);
  const person = factories.createPerson();
  assert.ok(person.rating >= 1 && person.rating <= 5);
  assert.match(person.email_address, /@/);
});
