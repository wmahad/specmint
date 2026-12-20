import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";

type Libc = "gnu" | "musl" | null;

const SUPPORTED: Record<string, [NodeJS.Platform, NodeJS.Architecture, Libc]> = {
  "darwin-arm64": ["darwin", "arm64", null],
  "darwin-x64": ["darwin", "x64", null],
  "linux-x64-gnu": ["linux", "x64", "gnu"],
  "linux-arm64-gnu": ["linux", "arm64", "gnu"],
  "linux-x64-musl": ["linux", "x64", "musl"],
  "linux-arm64-musl": ["linux", "arm64", "musl"],
  "win32-x64-msvc": ["win32", "x64", null],
};

export const SUPPORTED_TARGETS: readonly string[] = Object.keys(SUPPORTED);

interface Report {
  header?: { glibcVersionRuntime?: string };
  sharedObjects?: string[];
}

export interface LibcProbes {
  lddFile(): string | null;
  report(): Report | null;
  lddVersion(): string | null;
}

export const systemProbes: LibcProbes = {
  lddFile() {
    try {
      return readFileSync("/usr/bin/ldd", "utf8");
    } catch {
      return null;
    }
  },
  report() {
    if (typeof process.report?.getReport !== "function") return null;
    Object.assign(process.report, { excludeNetwork: true });
    return process.report.getReport() as Report;
  },
  lddVersion() {
    const result = spawnSync("ldd", ["--version"], { encoding: "utf8" });
    if (result.error) return null;
    return `${result.stdout}${result.stderr}`;
  },
};

function isMuslFile(file: string): boolean {
  return file.includes("libc.musl-") || file.includes("ld-musl-");
}

export function isMusl(probes: LibcProbes = systemProbes): boolean {
  const ldd = probes.lddFile();
  if (ldd !== null) return ldd.includes("musl");

  let report: Report | null = null;
  try {
    report = probes.report();
  } catch {
    report = null;
  }
  if (report) {
    if (report.header?.glibcVersionRuntime) return false;
    return Array.isArray(report.sharedObjects) && report.sharedObjects.some(isMuslFile);
  }

  return probes.lddVersion()?.includes("musl") ?? false;
}

interface Host {
  platform: NodeJS.Platform;
  arch: NodeJS.Architecture;
  isMusl(): boolean;
}

const currentHost: Host = {
  platform: process.platform,
  arch: process.arch,
  isMusl,
};

export function platformArchString(host: Host = currentHost): string | null {
  const libc: Libc = host.platform === "linux" ? (host.isMusl() ? "musl" : "gnu") : null;
  for (const [key, [p, a, l]] of Object.entries(SUPPORTED)) {
    if (p === host.platform && a === host.arch && l === libc) return key;
  }
  return null;
}

export function nodeFileName(binaryName: string, target: string): string {
  return `${binaryName}.${target}.node`;
}

export function platformPackageName(packageName: string, target: string): string {
  return `${packageName}-${target}`;
}
