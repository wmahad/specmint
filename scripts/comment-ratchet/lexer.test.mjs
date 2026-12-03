import assert from "node:assert/strict";
import { test } from "node:test";

import { hashCommentLines, slashCommentLines } from "./lexer.mjs";

const rust = (source) => [...slashCommentLines(source, { rust: true }).keys()];
const js = (source) => [...slashCommentLines(source, { rust: false }).keys()];
const hash = (source) => [...hashCommentLines(source).keys()];

test("rust line, doc and nested block comments count, one entry per line", () => {
  assert.deepEqual(rust("// a\n/// b\n//! c\nfn f() {} // d\n/* e\n /* f */ g\n*/\n"), [
    1, 2, 3, 4, 5, 6, 7,
  ]);
});

test("rust strings, raw strings, chars and lifetimes hide comment markers", () => {
  const source = [
    'let s = "http://x // no";',
    'let r = r#"a "// no" b"#;',
    "let c = '/'; let q = '\\''; let d = '\"';",
    "fn f<'a>(x: &'a str) {}",
    'let b = b"//no"; let br = br"/* no */";',
  ].join("\n");
  assert.deepEqual(rust(source), []);
});

test("js strings and templates hide comment markers, including nested templates", () => {
  const source = [
    "const a = \"x // no\", b = 'y /* no */';",
    "const t = `z ${\"q\" + `// no ${1}`} // no`;",
    "const n = `a${`//x`}`;",
    "const o = `${{ a: 1 }.a} // no`;",
  ].join("\n");
  assert.deepEqual(js(source), []);
});

test("a regex after an operator or keyword is not a comment; division is", () => {
  assert.deepEqual(js("const re = /\\/\\/ not/g;\nreturn /[/*]/.test(x);\nconst t = typeof /a/;"), []);
  assert.deepEqual(js("const d = a / b; // yes\nconst e = (x) / 2;"), [1]);
});

test("a comment does not decide whether a following slash is a regex", () => {
  assert.deepEqual(js("x = a /* c */ / b; // d"), [1]);
  assert.deepEqual(js("f(/* c */ /[/*]/);\ny();"), [1]);
});

test("js block comments do not nest", () => {
  assert.deepEqual(js("/* a /* b */ c();\nd();"), [1]);
});

test("toml and yaml # comments count outside quotes and triple-quoted strings", () => {
  const source = [
    "# a",
    'x = "# no"',
    "y = 1 # b",
    "ref: '#/components/schemas/Pet'",
    'banner = """',
    "## no",
    '"""',
    "z = 'it''s' # c",
  ].join("\n");
  assert.deepEqual(hash(source), [1, 3, 8]);
});
