export type CaseStyle = "PascalCase" | "CamelCase" | "SnakeCase";
export type EnumMemberStrategy = "kubbCompat" | "case" | "preserve";
export type OverrideKind = "schemaName" | "operationId";
export type MswParser = "faker" | "data";
export type EnumStyle = "enum" | "literal" | "asConst";
export type ObjectSyntax = "type" | "interface";

export interface Config {
  adapter?: AdapterConfig;
  cache?: CacheConfig;
  input: string;
  naming?: NamingConfig;
  output: OutputConfig;
  plugins?: {
    faker?: boolean | FakerOptions;
    msw?: boolean | MswOptions;
    ts?: boolean | TsOptions;
    zod?: boolean | ZodOptions;
  };
  root?: string | null;
}
export interface AdapterConfig {
  validate?: boolean;
}
export interface CacheConfig {
  dir?: string;
  useContentHash?: boolean;
  useEtag?: boolean;
}
export interface NamingConfig {
  enumMember?: EnumMemberNamingRule;
  operation?: IdentNamingRule;
  overrides?: NamingOverride[];
  schema?: IdentNamingRule;
}
export interface EnumMemberNamingRule {
  case?: CaseStyle;
  digitPrefix?: boolean;
  preserveAllCaps?: boolean;
  preserveScreamingSnake?: boolean;
  strategy?: EnumMemberStrategy;
}
export interface IdentNamingRule {
  case?: CaseStyle;
  prefix?: string;
  preserveValidIdentifier?: boolean;
  suffix?: string;
}
export interface NamingOverride {
  enumMember?: EnumMemberNamingPatch | null;
  match: OverrideMatch;
  operation?: IdentNamingPatch | null;
  rename?: string | null;
  schema?: IdentNamingPatch | null;
}
export interface EnumMemberNamingPatch {
  case?: CaseStyle | null;
  digitPrefix?: boolean | null;
  preserveAllCaps?: boolean | null;
  preserveScreamingSnake?: boolean | null;
  strategy?: EnumMemberStrategy | null;
}
export interface OverrideMatch {
  kind: OverrideKind;
  pattern: string;
}
export interface IdentNamingPatch {
  case?: CaseStyle | null;
  prefix?: string | null;
  preserveValidIdentifier?: boolean | null;
  suffix?: string | null;
}
export interface OutputConfig {
  banner?: string;
  clean?: boolean;
  path: string;
}
export interface FakerOptions {
  naming?: AffixNamingPatch;
  output?: PluginOutput;
  overrides?: AffixOverride[];
  seed?: number;
}
export interface AffixNamingPatch {
  case?: CaseStyle | null;
  prefix?: string | null;
  suffix?: string | null;
}
export interface PluginOutput {
  path: string;
}
export interface AffixOverride {
  match: OverrideMatch;
  naming: AffixNamingPatch;
}
export interface MswOptions {
  baseURL?: string;
  handlers?: boolean;
  naming?: AffixNamingPatch;
  output?: PluginOutput;
  overrides?: AffixOverride[];
  parser?: MswParser;
}
export interface TsOptions {
  compact?: boolean;
  enum?: EnumOptions;
  output?: PluginOutput;
  overrides?: TsOverride[];
  stripReadonly?: boolean;
  syntaxType?: ObjectSyntax;
}
export interface EnumOptions {
  type?: EnumStyle;
}
export interface TsOverride {
  enum?: EnumOverride | null;
  match: OverrideMatch;
  syntaxType?: ObjectSyntax | null;
}
export interface EnumOverride {
  type?: EnumStyle | null;
}
export interface ZodOptions {
  importPath?: string;
  inferred?: boolean;
  naming?: AffixNamingPatch;
  output?: PluginOutput;
}
