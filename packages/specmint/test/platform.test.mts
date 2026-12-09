import assert from "node:assert/strict";
import { test } from "node:test";

import { type LibcProbes, isMusl, platformArchString } from "../src/platform.mts";

function probes(overrides: Partial<LibcProbes>): LibcProbes {
  return {
    lddFile: () => null,
    report: () => null,
    lddVersion: () => null,
    ...overrides,
  };
}

const unreachable = () => {
  throw new Error("probe should not run");
};

test("an ldd script that mentions musl means musl", () => {
  assert.equal(isMusl(probes({ lddFile: () => "#!/bin/sh\nexec /lib/ld-musl-x86_64.so.1 --list" })), true);
});

test("an ldd script without musl means glibc, without asking the report", () => {
  assert.equal(isMusl(probes({ lddFile: () => "#!/bin/bash\nTEXTDOMAIN=libc", report: unreachable })), false);
});

test("a report with a glibc runtime version means glibc", () => {
  assert.equal(isMusl(probes({ report: () => ({ header: { glibcVersionRuntime: "2.39" } }), lddVersion: unreachable })), false);
});

test("a report without a glibc version but with a musl loader means musl", () => {
  const report = { header: {}, sharedObjects: ["/lib/ld-musl-aarch64.so.1", "/usr/lib/libstdc++.so.6"] };
  assert.equal(isMusl(probes({ report: () => report })), true);
});

test("a report with neither a glibc version nor a musl loader means glibc", () => {
  assert.equal(isMusl(probes({ report: () => ({ header: {}, sharedObjects: [] }) })), false);
});

test("a report that throws falls through to ldd --version", () => {
  const throwing = () => {
    throw new Error("report failed");
  };
  assert.equal(isMusl(probes({ report: throwing, lddVersion: () => "musl libc (x86_64)" })), true);
  assert.equal(isMusl(probes({ report: throwing, lddVersion: () => "ldd (GNU libc) 2.39" })), false);
});

test("without ldd or a report, ldd --version decides", () => {
  assert.equal(isMusl(probes({ lddVersion: () => "musl libc (x86_64)\nVersion 1.2.5" })), true);
  assert.equal(isMusl(probes({ lddVersion: () => "ldd (GNU libc) 2.39" })), false);
  assert.equal(isMusl(probes({})), false);
});

test("linux picks the gnu or musl binary by libc", () => {
  assert.equal(platformArchString({ platform: "linux", arch: "x64", isMusl: () => false }), "linux-x64-gnu");
  assert.equal(platformArchString({ platform: "linux", arch: "x64", isMusl: () => true }), "linux-x64-musl");
  assert.equal(platformArchString({ platform: "linux", arch: "arm64", isMusl: () => false }), "linux-arm64-gnu");
  assert.equal(platformArchString({ platform: "linux", arch: "arm64", isMusl: () => true }), "linux-arm64-musl");
});

test("other platforms never check libc", () => {
  assert.equal(platformArchString({ platform: "darwin", arch: "arm64", isMusl: unreachable }), "darwin-arm64");
  assert.equal(platformArchString({ platform: "win32", arch: "x64", isMusl: unreachable }), "win32-x64-msvc");
  assert.equal(platformArchString({ platform: "freebsd", arch: "x64", isMusl: unreachable }), null);
});
