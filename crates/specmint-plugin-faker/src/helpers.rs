use std::cell::{Cell, RefCell};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Helper {
    ArrayOf,
    ApplyOverrides,
    SyncedPagination,
    FromPattern,
}

#[derive(Default)]
pub struct Helpers {
    used: RefCell<HashSet<Helper>>,
    date_library: Cell<bool>,
}

impl Helpers {
    pub fn name(&self, helper: Helper) -> &'static str {
        self.used.borrow_mut().insert(helper);
        match helper {
            Helper::ArrayOf => "arrayOf",
            Helper::ApplyOverrides => "applyOverrides",
            Helper::SyncedPagination => "withSyncedPagination",
            Helper::FromPattern => "fromPattern",
        }
    }

    pub fn uses(&self, helper: Helper) -> bool {
        self.used.borrow().contains(&helper)
    }

    pub fn use_date_library(&self) {
        self.date_library.set(true);
    }

    pub fn uses_date_library(&self) -> bool {
        self.date_library.get()
    }

    pub fn prelude(&self) -> String {
        let used = self.used.borrow();
        let mut prelude: String = [
            (Helper::ArrayOf, ARRAY_OF),
            (Helper::ApplyOverrides, APPLY_OVERRIDES),
            (Helper::SyncedPagination, PAGINATION),
            (Helper::FromPattern, FROM_PATTERN),
        ]
        .into_iter()
        .filter(|(helper, _)| used.contains(helper))
        .map(|(_, source)| source)
        .collect();
        prelude.push_str(CONFIGURE_FAKER);
        prelude
    }
}

const ARRAY_OF: &str = r#"function arrayOf<T>(item: () => T, count: { min: number; max: number } = { min: 1, max: 3 }): T[] {
  return faker.helpers.multiple(item, { count });
}

"#;

const APPLY_OVERRIDES: &str = r#"function applyOverrides<T>(base: T, overrides: Partial<T>): T {
  if (overrides === null || overrides === undefined) return base;
  if (Array.isArray(overrides)) return overrides as T;
  if (typeof overrides !== 'object') return overrides as T;
  if (typeof base !== 'object' || base === null || Array.isArray(base)) return overrides as T;
  return { ...(base as Record<string, unknown>), ...(overrides as Record<string, unknown>) } as T;
}

"#;

const PAGINATION: &str = r#"type PaginationPaths = {
  list: string[];
  count: string[][];
  page: string[][];
  pages: string[][];
  pageSize: string[][];
  offset: string[][];
};

function readPath(value: unknown, path: string[]): unknown {
  let current = value;
  for (const key of path) {
    if (typeof current !== 'object' || current === null) return undefined;
    current = (current as Record<string, unknown>)[key];
  }
  return current;
}

function writePath(value: unknown, path: string[], next: unknown): unknown {
  if (path.length === 0) return next;
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return value;
  const record = value as Record<string, unknown>;
  const [key, ...rest] = path;
  if (key === undefined || !(key in record)) return value;
  return { ...record, [key]: writePath(record[key], rest, next) };
}

function withSyncedPagination<T>(value: T, paths: PaginationPaths, overrides?: unknown): T {
  const list = readPath(value, paths.list);
  if (!Array.isArray(list)) return value;
  let result: unknown = value;
  const sync = (fieldPaths: string[][], fieldValue: number) => {
    for (const path of fieldPaths) {
      if (readPath(overrides, path) === undefined) result = writePath(result, path, fieldValue);
    }
  };
  const firstNumber = (fieldPaths: string[][]) =>
    fieldPaths
      .map((path) => readPath(result, path))
      .find((field): field is number => typeof field === 'number' && field > 0);
  sync(paths.count, list.length);
  sync(paths.page, 1);
  sync(paths.offset, 0);
  const count = firstNumber(paths.count) ?? list.length;
  const pageSize = firstNumber(paths.pageSize);
  sync(paths.pages, pageSize === undefined ? 1 : Math.max(1, Math.ceil(count / pageSize)));
  return result as T;
}

"#;

const FROM_PATTERN: &str = r#"function fromPattern(pattern: RegExp): string {
  const generator = new RandExp(pattern);
  generator.randInt = (min, max) => faker.number.int({ min, max });
  for (const [, from, to, single] of pattern.source.matchAll(/([^\x20-\x7e])-([^\x20-\x7e])|([^\x20-\x7e])/gu)) {
    const low = (from ?? single)!.codePointAt(0)!;
    const high = (to ?? single)!.codePointAt(0)!;
    if (low <= high) generator.defaultRange.add(low, high);
  }
  const value = generator.gen();
  if (pattern.test(value)) return value;
  for (const [escape, code] of [['\\t', 9], ['\\n', 10], ['\\r', 13]] as const) {
    if (pattern.source.includes(escape)) generator.defaultRange.add(code, code);
  }
  generator.defaultRange.add(0xa1, 0x2ff);
  return generator.gen();
}

"#;

const CONFIGURE_FAKER: &str = r#"export function configureFaker(opts: { seed?: number | number[] }): void {
  if (opts.seed !== undefined) faker.seed(opts.seed);
}
"#;
