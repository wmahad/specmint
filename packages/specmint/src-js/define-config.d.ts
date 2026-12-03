export type CaseStyle = "PascalCase" | "CamelCase" | "SnakeCase";
export type EnumMemberStrategy = "kubbCompat" | "case" | "preserve";
export type EnumType = "enum" | "literal" | "asConst";
export type SyntaxType = "type" | "interface";
export type OverrideKind = "schemaName" | "operationId";

export interface SpecmintCache {
  dir?: string;
  useEtag?: boolean;
  useContentHash?: boolean;
}

export interface SpecmintOutput {
  path: string;
  /** Delete the output folder before writing. Defaults to `false`. */
  clean?: boolean;
  banner?: string;
}

export interface SpecmintAdapter {
  validate?: boolean;
}

export interface SpecmintIdentNamingRule {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
  preserveValidIdentifier?: boolean;
}

export interface SpecmintEnumMemberNamingRule {
  strategy?: EnumMemberStrategy;
  /** Used when `strategy` is `"case"`. */
  case?: CaseStyle;
  digitPrefix?: boolean;
  preserveScreamingSnake?: boolean;
  preserveAllCaps?: boolean;
}

export interface SpecmintAffixNamingPatch {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
}

export interface SpecmintMatch {
  kind: OverrideKind;
  pattern: string;
}

export interface SpecmintAffixOverride {
  match: SpecmintMatch;
  naming: SpecmintAffixNamingPatch;
}

export interface SpecmintNamingOverride {
  match: SpecmintMatch;
  /** Replace the resolved schema or type name entirely. */
  rename?: string;
  schema?: SpecmintIdentNamingRule;
  enumMember?: SpecmintEnumMemberNamingRule;
  operation?: SpecmintIdentNamingRule;
}

export interface SpecmintNaming {
  schema?: SpecmintIdentNamingRule;
  enumMember?: SpecmintEnumMemberNamingRule;
  operation?: SpecmintIdentNamingRule;
  overrides?: SpecmintNamingOverride[];
}

export interface SpecmintPluginOutput {
  /** The file the plugin writes, relative to `output.path`. */
  path: string;
}

export interface SpecmintTsOptions {
  output?: SpecmintPluginOutput;
  enum?: { type?: EnumType };
  /** Unions, intersections and nullable objects always stay `type`. */
  syntaxType?: SyntaxType;
  stripReadonly?: boolean;
  compact?: boolean;
  overrides?: {
    match: SpecmintMatch;
    enum?: { type?: EnumType };
    syntaxType?: SyntaxType;
  }[];
}

export interface SpecmintFakerOptions {
  output?: SpecmintPluginOutput;
  seed?: number;
  /** `prefix + type name + suffix`. Defaults to prefix `"create"`, no suffix. */
  naming?: SpecmintAffixNamingPatch;
  overrides?: SpecmintAffixOverride[];
}

export interface SpecmintMswOptions {
  output?: SpecmintPluginOutput;
  /** `"faker"` fills success bodies from the faker plugin, which must be on; `"data"` uses the data you pass. */
  parser?: "faker" | "data";
  baseURL?: string;
  /** Also export a `handlers` array of every handler. */
  handlers?: boolean;
  /** `prefix + operation id cased by case + suffix`. Defaults to `"CamelCase"`, suffix `"Handler"`. */
  naming?: SpecmintAffixNamingPatch;
  overrides?: SpecmintAffixOverride[];
}

export interface SpecmintZodOptions {
  output?: SpecmintPluginOutput;
  inferred?: boolean;
  /** `prefix + type name cased by case + suffix`. Defaults to `"CamelCase"`, suffix `"Schema"`. */
  naming?: SpecmintAffixNamingPatch;
}

/** A plugin is off when missing or `false`, on with defaults when `true`, and on with options when an object. */
export interface SpecmintPlugins {
  ts?: boolean | SpecmintTsOptions;
  faker?: boolean | SpecmintFakerOptions;
  msw?: boolean | SpecmintMswOptions;
  zod?: boolean | SpecmintZodOptions;
}

export interface SpecmintConfig {
  /** A local file path or an `http(s)://` URL. */
  input: string;
  cache?: SpecmintCache;
  output: SpecmintOutput;
  adapter?: SpecmintAdapter;
  naming?: SpecmintNaming;
  plugins?: SpecmintPlugins;
}

export declare function defineConfig(config: SpecmintConfig): SpecmintConfig;
