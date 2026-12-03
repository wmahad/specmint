import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const BASELINE = "comment-baseline.json";
const RUST = /\.rs$/;
const JS = /\.(?:[cm]?js|[cm]?ts|tsx)$/;

function sourceFiles(paths) {
  const tracked = execFileSync("git", ["ls-files", "-z", "--", ...paths], { encoding: "utf8" })
    .split("\0")
    .filter((file) => RUST.test(file) || JS.test(file));
  return tracked.sort();
}

function commentLines(source, rust) {
  const lines = new Map();
  let line = 1;
  let i = 0;
  const templateDepths = [];
  let braceDepth = 0;
  let lastSignificant = "";

  const mark = (text) => {
    const existing = lines.get(line);
    lines.set(line, existing === undefined ? text : `${existing} ${text}`);
  };
  const advance = () => {
    if (source[i] === "\n") line += 1;
    i += 1;
  };
  const skipQuoted = (quote) => {
    advance();
    while (i < source.length && source[i] !== quote) {
      if (source[i] === "\\") advance();
      advance();
    }
    advance();
  };

  while (i < source.length) {
    const c = source[i];
    const next = source[i + 1];

    if (c === "/" && next === "/") {
      const end = source.indexOf("\n", i);
      const stop = end === -1 ? source.length : end;
      mark(source.slice(i, stop).trim());
      i = stop;
      continue;
    }
    if (c === "/" && next === "*") {
      let depth = 0;
      let text = "";
      do {
        if (source[i] === "/" && source[i + 1] === "*" && (rust || depth === 0)) {
          depth += 1;
          text += "/*";
          i += 2;
        } else if (source[i] === "*" && source[i + 1] === "/") {
          depth -= 1;
          text += "*/";
          i += 2;
        } else if (source[i] === "\n") {
          mark(text.trim());
          text = "";
          advance();
        } else {
          text += source[i];
          i += 1;
        }
      } while (i < source.length && depth > 0);
      if (text.trim()) mark(text.trim());
      lastSignificant = "/";
      continue;
    }

    if (rust) {
      const raw = /^b?r(#*)"/.exec(source.slice(i, i + 40));
      if (raw && !/\w/.test(source[i - 1] ?? "")) {
        const close = `"${raw[1]}`;
        i += raw[0].length;
        while (i < source.length && !source.startsWith(close, i)) advance();
        i += close.length;
        lastSignificant = '"';
        continue;
      }
      if (c === '"') {
        skipQuoted('"');
        lastSignificant = '"';
        continue;
      }
      if (c === "'") {
        if (next === "\\" || source[i + 2] === "'") {
          skipQuoted("'");
        } else {
          i += 1;
        }
        continue;
      }
    } else {
      if (c === '"' || c === "'") {
        skipQuoted(c);
        lastSignificant = '"';
        continue;
      }
      if (c === "`" || (c === "}" && templateDepths.at(-1) === braceDepth)) {
        if (c === "}") templateDepths.pop();
        advance();
        while (i < source.length && source[i] !== "`") {
          if (source[i] === "\\") {
            advance();
          } else if (source[i] === "$" && source[i + 1] === "{") {
            i += 2;
            templateDepths.push(braceDepth);
            break;
          }
          advance();
        }
        if (source[i] === "`") advance();
        lastSignificant = '"';
        continue;
      }
      if (c === "{") braceDepth += 1;
      if (c === "}") braceDepth -= 1;
      if (c === "/" && /^$|[(,=:[!&|?{};+\-*%<>~^]$/.test(lastSignificant)) {
        advance();
        let inClass = false;
        while (i < source.length && source[i] !== "\n") {
          if (source[i] === "\\") advance();
          else if (source[i] === "[") inClass = true;
          else if (source[i] === "]") inClass = false;
          else if (source[i] === "/" && !inClass) break;
          advance();
        }
        advance();
        lastSignificant = '"';
        continue;
      }
    }

    if (!/\s/.test(c)) lastSignificant = c;
    advance();
  }
  return lines;
}

function countAll(files) {
  const counts = {};
  for (const file of files) {
    const n = commentLines(readFileSync(file, "utf8"), RUST.test(file)).size;
    if (n > 0) counts[file] = n;
  }
  return counts;
}

function readBaseline() {
  try {
    return JSON.parse(readFileSync(BASELINE, "utf8"));
  } catch (error) {
    if (error.code === "ENOENT") return {};
    throw error;
  }
}

function writeBaseline(counts) {
  const sorted = Object.fromEntries(Object.entries(counts).sort(([a], [b]) => a.localeCompare(b)));
  writeFileSync(BASELINE, `${JSON.stringify(sorted, null, 2)}\n`);
}

const [mode, ...paths] = process.argv.slice(2);

if (mode === "--list") {
  for (const file of sourceFiles(paths)) {
    for (const [line, text] of commentLines(readFileSync(file, "utf8"), RUST.test(file))) {
      console.log(`${file}:${line}: ${text}`);
    }
  }
} else if (mode === "--init") {
  writeBaseline(countAll(sourceFiles([])));
} else if (mode === "--update") {
  const baseline = readBaseline();
  const counts = countAll(sourceFiles([]));
  const raised = Object.entries(counts).filter(([file, n]) => n > (baseline[file] ?? 0));
  if (raised.length > 0) {
    for (const [file, n] of raised) {
      console.error(`${file}: ${n} comment lines, baseline allows ${baseline[file] ?? 0}`);
    }
    console.error("--update only lowers the baseline. Delete the new comments instead.");
    process.exit(1);
  }
  writeBaseline(counts);
} else if (mode === undefined) {
  const baseline = readBaseline();
  const counts = countAll(sourceFiles([]));
  let failed = false;
  for (const [file, n] of Object.entries(counts)) {
    const allowed = baseline[file] ?? 0;
    if (n > allowed) {
      console.error(`${file}: ${n} comment lines, baseline allows ${allowed}`);
      failed = true;
    }
  }
  const stale = Object.entries(baseline).filter(([file, n]) => (counts[file] ?? 0) < n);
  if (stale.length > 0) {
    for (const [file, n] of stale) {
      console.error(`${file}: baseline allows ${n} comment lines, file has ${counts[file] ?? 0}`);
    }
    console.error("Run `node scripts/comment-ratchet.mjs --update` to lower the baseline.");
    failed = true;
  }
  if (failed) process.exit(1);
  const total = Object.values(counts).reduce((sum, n) => sum + n, 0);
  console.log(`comment ratchet: ${total} comment lines, none above the baseline`);
} else {
  console.error("usage: node scripts/comment-ratchet.mjs [--list [path...] | --update | --init]");
  process.exit(2);
}
