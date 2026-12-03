const REGEX_AFTER_KEYWORDS = new Set([
  "await",
  "case",
  "delete",
  "do",
  "else",
  "in",
  "instanceof",
  "new",
  "of",
  "return",
  "throw",
  "typeof",
  "void",
  "yield",
]);
const REGEX_AFTER_PUNCTUATION = /[(,=:[!&|?{};+\-*%<>~^]/;

export function hashCommentLines(source) {
  const lines = new Map();
  let multiline = null;
  source.split("\n").forEach((text, index) => {
    let quote = null;
    for (let i = 0; i < text.length; i += 1) {
      const c = text[i];
      const triple = text.slice(i, i + 3);
      if (multiline) {
        if (triple === multiline) {
          multiline = null;
          i += 2;
        }
      } else if (quote) {
        if (c === "\\" && quote === '"') i += 1;
        else if (c === quote) quote = null;
      } else if (triple === '"""' || triple === "'''") {
        multiline = triple;
        i += 2;
      } else if (c === '"' || c === "'") {
        quote = c;
      } else if (c === "#" && (i === 0 || /\s/.test(text[i - 1]))) {
        lines.set(index + 1, text.slice(i).trim());
        break;
      }
    }
  });
  return lines;
}

export function slashCommentLines(source, { rust }) {
  const lines = new Map();
  let line = 1;
  let i = 0;
  const templateDepths = [];
  let braceDepth = 0;
  let previous = { kind: "start" };

  const mark = (text) => {
    if (!text) return;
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
  const skipBlockComment = () => {
    let depth = 0;
    let text = "";
    do {
      if (source.startsWith("/*", i) && (rust || depth === 0)) {
        depth += 1;
        text += "/*";
        i += 2;
      } else if (source.startsWith("*/", i)) {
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
    mark(text.trim());
  };
  const skipTemplateText = () => {
    while (i < source.length) {
      if (source[i] === "`") {
        advance();
        return;
      }
      if (source.startsWith("${", i)) {
        i += 2;
        templateDepths.push(braceDepth);
        return;
      }
      if (source[i] === "\\") advance();
      advance();
    }
  };
  const skipRegex = () => {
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
  };
  const regexCanStart = () =>
    previous.kind === "start" ||
    (previous.kind === "punctuation" && REGEX_AFTER_PUNCTUATION.test(previous.value)) ||
    (previous.kind === "word" && REGEX_AFTER_KEYWORDS.has(previous.value));

  while (i < source.length) {
    const c = source[i];

    if (source.startsWith("//", i)) {
      const end = source.indexOf("\n", i);
      const stop = end === -1 ? source.length : end;
      mark(source.slice(i, stop).trim());
      i = stop;
      continue;
    }
    if (source.startsWith("/*", i)) {
      skipBlockComment();
      continue;
    }

    if (rust) {
      const raw = /^b?r(#*)"/.exec(source.slice(i, i + 40));
      if (raw && !/\w/.test(source[i - 1] ?? "")) {
        const close = `"${raw[1]}`;
        i += raw[0].length;
        while (i < source.length && !source.startsWith(close, i)) advance();
        i += close.length;
        continue;
      }
      if (c === '"') {
        skipQuoted('"');
        continue;
      }
      if (c === "'") {
        if (source[i + 1] === "\\" || source[i + 2] === "'") skipQuoted("'");
        else i += 1;
        continue;
      }
    } else {
      if (c === '"' || c === "'") {
        skipQuoted(c);
        previous = { kind: "operand" };
        continue;
      }
      if (c === "`") {
        advance();
        skipTemplateText();
        previous = { kind: "operand" };
        continue;
      }
      if (c === "}" && templateDepths.at(-1) === braceDepth) {
        templateDepths.pop();
        advance();
        skipTemplateText();
        previous = { kind: "operand" };
        continue;
      }
      if (c === "/" && regexCanStart()) {
        skipRegex();
        previous = { kind: "operand" };
        continue;
      }
      if (c === "{") braceDepth += 1;
      if (c === "}") braceDepth -= 1;
    }

    if (/[\w$]/.test(c)) {
      const word = /^[\w$]+/.exec(source.slice(i))[0];
      i += word.length;
      previous = { kind: "word", value: word };
      continue;
    }
    if (!/\s/.test(c)) previous = { kind: "punctuation", value: c };
    advance();
  }
  return lines;
}
