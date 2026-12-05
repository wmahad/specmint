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
  path: string;
}

export interface SpecmintTsOptions {
  output?: SpecmintPluginOutput;
  enum?: { type?: EnumType };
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
  naming?: SpecmintAffixNamingPatch;
  overrides?: SpecmintAffixOverride[];
}

export interface SpecmintMswOptions {
  output?: SpecmintPluginOutput;
  parser?: "faker" | "data";
  baseURL?: string;
  handlers?: boolean;
  naming?: SpecmintAffixNamingPatch;
  overrides?: SpecmintAffixOverride[];
}

export interface SpecmintZodOptions {
  output?: SpecmintPluginOutput;
  inferred?: boolean;
  naming?: SpecmintAffixNamingPatch;
}

export interface SpecmintPlugins {
  ts?: boolean | SpecmintTsOptions;
  faker?: boolean | SpecmintFakerOptions;
  msw?: boolean | SpecmintMswOptions;
  zod?: boolean | SpecmintZodOptions;
}

export interface SpecmintConfig {
  root?: string;
  input: string;
  cache?: SpecmintCache;
  output: SpecmintOutput;
  adapter?: SpecmintAdapter;
  naming?: SpecmintNaming;
  plugins?: SpecmintPlugins;
}

export function defineConfig(config: SpecmintConfig): SpecmintConfig {
  return config;
}
