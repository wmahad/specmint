export type FilterKind = "tag" | "operationId" | "path" | "method" | "contentType" | "schemaName";
export type CaseStyle = "PascalCase" | "CamelCase" | "SnakeCase";
export type EnumMemberStrategy = "kubbCompat" | "case" | "preserve";
export type OverrideKind = "schemaName" | "operationId";
export type DefaultBanner = "simple" | "full" | false;
export type MswParser = "faker" | "data";
export type EnumStyle = "enum" | "literal" | "asConst";
export type ObjectSyntax = "type" | "interface";

export interface Config {
  adapter?: AdapterConfig;
  cache?: CacheConfig;
  exclude?: Filter[];
  include?: Filter[];
  input: string;
  naming?: NamingConfig;
  output: OutputConfig;
  plugins?: {
    faker?: boolean | FakerOptions;
    msw?: boolean | MswOptions;
    ts?: boolean | TsOptions;
    zod?: boolean | ZodOptions;
  };
  root?: string;
}
export interface AdapterConfig {
  validate?: boolean;
}
export interface CacheConfig {
  dir?: string;
  useContentHash?: boolean;
  useEtag?: boolean;
}
export interface Filter {
  pattern: string;
  type: FilterKind;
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
  enumMember?: EnumMemberNamingPatch;
  match: OverrideMatch;
  operation?: IdentNamingPatch;
  rename?: string;
  schema?: IdentNamingPatch;
}
export interface EnumMemberNamingPatch {
  case?: CaseStyle;
  digitPrefix?: boolean;
  preserveAllCaps?: boolean;
  preserveScreamingSnake?: boolean;
  strategy?: EnumMemberStrategy;
}
export interface OverrideMatch {
  kind: OverrideKind;
  pattern: string;
}
export interface IdentNamingPatch {
  case?: CaseStyle;
  prefix?: string;
  preserveValidIdentifier?: boolean;
  suffix?: string;
}
export interface OutputConfig {
  banner?: string;
  clean?: boolean;
  defaultBanner?: DefaultBanner;
  footer?: string;
  path: string;
}
export interface FakerOptions {
  naming?: AffixNamingPatch;
  output?: PluginOutput;
  overrides?: AffixOverride[];
  seed?: number;
}
export interface AffixNamingPatch {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
}
export interface PluginOutput {
  banner?: string;
  footer?: string;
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
  enum?: EnumOverride;
  match: OverrideMatch;
  syntaxType?: ObjectSyntax;
}
export interface EnumOverride {
  type?: EnumStyle;
}
export interface ZodOptions {
  importPath?: string;
  inferred?: boolean;
  naming?: AffixNamingPatch;
  output?: PluginOutput;
}
