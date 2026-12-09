export type Validation = boolean | "strict";
export type FilterType = "tag" | "operationId" | "path" | "method" | "contentType" | "schemaName";
export type Input =
  | string
  | {
      [k: string]: unknown | undefined;
    };
export type CaseStyle = "PascalCase" | "CamelCase" | "SnakeCase";
export type EnumMemberStrategy = "kubbCompat" | "case" | "preserve";
export type OverrideKind = "schemaName" | "operationId";
export type DefaultBanner = "simple" | "full" | false;
export type ImportExtension = "" | ".js" | ".ts";
export type FakerLocale =
  | "af_ZA"
  | "ar"
  | "az"
  | "bn_BD"
  | "cs_CZ"
  | "cy"
  | "da"
  | "de"
  | "de_AT"
  | "de_CH"
  | "dv"
  | "el"
  | "en"
  | "en_AU"
  | "en_AU_ocker"
  | "en_BORK"
  | "en_CA"
  | "en_GB"
  | "en_GH"
  | "en_HK"
  | "en_IE"
  | "en_IN"
  | "en_NG"
  | "en_NP"
  | "en_US"
  | "en_ZA"
  | "eo"
  | "es"
  | "es_MX"
  | "fa"
  | "fi"
  | "fr"
  | "fr_BE"
  | "fr_CA"
  | "fr_CH"
  | "fr_LU"
  | "fr_SN"
  | "he"
  | "hr"
  | "hu"
  | "hy"
  | "id_ID"
  | "it"
  | "ja"
  | "ka_GE"
  | "ko"
  | "ku_ckb"
  | "ku_kmr_latin"
  | "lv"
  | "mk"
  | "mn_MN_cyrl"
  | "nb_NO"
  | "ne"
  | "nl"
  | "nl_BE"
  | "pl"
  | "pt_BR"
  | "pt_PT"
  | "ro"
  | "ro_MD"
  | "ru"
  | "sk"
  | "sl_SI"
  | "sr_RS_latin"
  | "sv"
  | "ta_IN"
  | "th"
  | "tr"
  | "uk"
  | "ur"
  | "uz_UZ_latin"
  | "vi"
  | "yo_NG"
  | "zh_CN"
  | "zh_TW"
  | "zu_ZA";
export type MswParser = "faker" | "data";
export type EnumStyle = "enum" | "literal" | "asConst";
export type ObjectSyntax = "type" | "interface";
export type Coercion = boolean | CoercionPick;
export type GuidType = "uuid" | "guid";
export type OneOfType = "union" | "xor";
export type RegexType = "literal" | "constructor";

export interface Config {
  adapter?: AdapterConfig;
  cache?: CacheConfig;
  exclude?: Filter[];
  include?: Filter[];
  input: Input;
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
  validate?: Validation;
}
export interface CacheConfig {
  dir?: string;
  useContentHash?: boolean;
  useEtag?: boolean;
}
export interface Filter {
  pattern: string;
  type: FilterType;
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
  extension?: ExtensionMap;
  footer?: string;
  path: string;
}
export interface ExtensionMap {
  ".ts"?: ImportExtension;
}
export interface FakerOptions {
  locale?: FakerLocale;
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
  coercion?: Coercion;
  guidType?: GuidType;
  importPath?: string;
  inferred?: boolean;
  naming?: AffixNamingPatch;
  oneOfType?: OneOfType;
  output?: PluginOutput;
  regexType?: RegexType;
}
export interface CoercionPick {
  dates?: boolean;
  numbers?: boolean;
  strings?: boolean;
}
