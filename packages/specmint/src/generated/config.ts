export type Input =
  | string
  | {
      [k: string]: unknown | undefined;
    };
export type DefaultBanner = "simple" | "full" | false;
export type ImportExtension = "" | ".js" | ".ts";
export type FormatSetting = "auto" | "prettier" | "biome" | "oxfmt" | "bun" | false;
export type LintSetting = "auto" | "eslint" | "biome" | "oxlint" | "bun" | false;
export type PostGenerateCommand = string | NamedCommand;
export type RootBarrel = false | RootBarrelOptions;
export type BarrelType = "named" | "all";
export type Validation = boolean | "strict";
export type DiscriminatorMode = "preserve" | "propagate";
export type DateType = "string" | "date";
export type IntegerType = "number" | "bigint";
export type UnknownType = "unknown" | "any";
export type EnumPlacement = "inline" | "root";
export type PathParamsCasing = "camelcase";
export type CaseStyle = "PascalCase" | "CamelCase" | "SnakeCase";
export type EnumMemberStrategy = "kubbCompat" | "case" | "preserve";
export type OverrideKind = "schemaName" | "operationId";
export type FilterType = "tag" | "operationId" | "path" | "method" | "contentType" | "schemaName";
export type PluginBarrel = false | PluginBarrelOptions;
export type EnumStyle = "enum" | "constEnum" | "literal" | "inlineLiteral" | "asConst";
export type ConstCasing = "camelCase" | "pascalCase";
export type KeyCasing = "screamingSnakeCase" | "snakeCase" | "pascalCase" | "camelCase" | "none";
export type ObjectSyntax = "type" | "interface";
export type OptionalType = "questionToken" | "undefined" | "questionTokenAndUndefined";
export type ArrayType = "array" | "generic";
export type OperationsMode = "export" | "inline";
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
export type Coercion = boolean | CoercionPick;
export type GuidType = "uuid" | "guid";
export type RegexType = "literal" | "constructor";
export type OneOfType = "union" | "xor";
export type Compile = boolean | CompileOptions;
export type TypeGuards = boolean | TypeGuardsPick;
export type ClientReturnType = "full" | "data" | "plain";
export type ClientValidator =
  | ("zod" | false)
  | {
      request?: "zod" | false;
      params?: "zod" | false;
      response?: "zod" | false;
    };
export type ClientTransport = "fetch" | "axios";
export type MethodGroupSetting = boolean | MethodGroupOptions;
export type KeyPreset = "url" | "operationId";
export type KeyPrefix = KeyEntry | KeyEntry[];
export type KeyEntry = string | number | boolean;
export type SuspenseSetting = boolean | SuspenseOptions;
export type InfiniteSetting = boolean | InfiniteOptions;
export type ParamPath = string | string[];
export type HookReturnType = "data" | "full";

export interface Config {
  name?: string;
  root?: string;
  input: Input;
  cache?: CacheConfig;
  output: OutputConfig;
  adapter?: AdapterConfig;
  naming?: NamingConfig;
  include?: Filter[];
  exclude?: Filter[];
  plugins?: {
    ts?: boolean | TsOptions;
    faker?: boolean | FakerOptions;
    msw?: boolean | MswOptions;
    zod?: boolean | ZodOptions;
    client?: boolean | ClientOptions;
    reactQuery?: boolean | ReactQueryOptions;
    vueQuery?: boolean | VueQueryOptions;
  };
}
export interface CacheConfig {
  dir?: string;
  useEtag?: boolean;
  useContentHash?: boolean;
}
export interface OutputConfig {
  path: string;
  clean?: boolean;
  banner?: string;
  footer?: string;
  defaultBanner?: DefaultBanner;
  extension?: ExtensionMap;
  format?: FormatSetting;
  lint?: LintSetting;
  postGenerate?: PostGenerateCommand[];
  barrel?: RootBarrel;
}
export interface ExtensionMap {
  ".ts"?: ImportExtension;
}
export interface NamedCommand {
  name?: string;
  command: string;
}
export interface RootBarrelOptions {
  type: BarrelType;
}
export interface AdapterConfig {
  validate?: Validation;
  discriminator?: DiscriminatorMode;
  dateType?: DateType;
  integerType?: IntegerType;
  unknownType?: UnknownType;
  emptySchemaType?: UnknownType;
  contentType?: string;
  server?: ServerSelection;
  enums?: EnumPlacement;
  pathParamsCasing?: PathParamsCasing;
}
export interface ServerSelection {
  index?: number;
  variables?: {
    [k: string]: string | undefined;
  };
}
export interface NamingConfig {
  schema?: IdentNamingRule;
  enumMember?: EnumMemberNamingRule;
  operation?: IdentNamingRule;
  overrides?: NamingOverride[];
}
export interface IdentNamingRule {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
  preserveValidIdentifier?: boolean;
}
export interface EnumMemberNamingRule {
  strategy?: EnumMemberStrategy;
  case?: CaseStyle;
  digitPrefix?: boolean;
  preserveScreamingSnake?: boolean;
  preserveAllCaps?: boolean;
}
export interface NamingOverride {
  match: OverrideMatch;
  rename?: string;
  schema?: IdentNamingPatch;
  enumMember?: EnumMemberNamingPatch;
  operation?: IdentNamingPatch;
}
export interface OverrideMatch {
  kind: OverrideKind;
  pattern: string;
}
export interface IdentNamingPatch {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
  preserveValidIdentifier?: boolean;
}
export interface EnumMemberNamingPatch {
  strategy?: EnumMemberStrategy;
  case?: CaseStyle;
  digitPrefix?: boolean;
  preserveScreamingSnake?: boolean;
  preserveAllCaps?: boolean;
}
export interface Filter {
  type: FilterType;
  pattern: string;
}
export interface TsOptions {
  output?: PluginOutput;
  enum?: EnumOptions;
  syntaxType?: ObjectSyntax;
  optionalType?: OptionalType;
  arrayType?: ArrayType;
  operations?: OperationsMode;
  stripReadonly?: boolean;
  compact?: boolean;
  overrides?: TsOverride[];
}
export interface PluginOutput {
  path: string;
  banner?: string;
  footer?: string;
  barrel?: PluginBarrel;
}
export interface PluginBarrelOptions {
  type: BarrelType;
  nested?: boolean;
  namespace?: boolean;
}
export interface EnumOptions {
  type?: EnumStyle;
  constCasing?: ConstCasing;
  typeSuffix?: string;
  keyCasing?: KeyCasing;
}
export interface TsOverride {
  match: OverrideMatch;
  enum?: EnumOverride;
  syntaxType?: ObjectSyntax;
}
export interface EnumOverride {
  type?: EnumStyle;
}
export interface FakerOptions {
  output?: PluginOutput;
  seed?: number | number[];
  locale?: FakerLocale;
  typeMode?: "inferred" | "schema";
  dateParser?: "faker" | "dayjs" | "moment";
  regexGenerator?: "faker" | "randexp";
  naming?: AffixNamingPatch;
  overrides?: AffixOverride[];
}
export interface AffixNamingPatch {
  case?: CaseStyle;
  prefix?: string;
  suffix?: string;
}
export interface AffixOverride {
  match: OverrideMatch;
  naming: AffixNamingPatch;
}
export interface MswOptions {
  output?: PluginOutput;
  parser?: MswParser;
  baseURL?: string;
  handlers?: boolean;
  naming?: AffixNamingPatch;
  overrides?: AffixOverride[];
}
export interface ZodOptions {
  output?: PluginOutput;
  importPath?: string;
  mini?: boolean;
  inferred?: boolean;
  naming?: AffixNamingPatch;
  coercion?: Coercion;
  guidType?: GuidType;
  regexType?: RegexType;
  oneOfType?: OneOfType;
  compile?: Compile;
  typeGuards?: TypeGuards;
}
export interface CoercionPick {
  dates?: boolean;
  strings?: boolean;
  numbers?: boolean;
}
export interface CompileOptions {
  strict?: boolean;
}
export interface TypeGuardsPick {
  is?: boolean;
  assert?: boolean;
}
export interface ClientOptions {
  output?: PluginOutput;
  baseURL?: string;
  throwOnErrorDefault?: boolean;
  returnType?: ClientReturnType;
  validator?: ClientValidator;
  transport?: ClientTransport;
  importPath?: string;
  naming?: AffixNamingPatch;
  overrides?: AffixOverride[];
}
export interface ReactQueryOptions {
  output?: PluginOutput;
  hooks?: boolean;
  query?: MethodGroupSetting;
  mutation?: MethodGroupSetting;
  queryKey?: KeyOptions;
  mutationKey?: KeyOptions;
  suspense?: SuspenseSetting;
  infinite?: InfiniteSetting;
  customOptions?: CustomOptions;
  returnType?: HookReturnType;
}
export interface MethodGroupOptions {
  methods?: string[];
  importPath?: string;
}
export interface KeyOptions {
  preset?: KeyPreset;
  prefix?: KeyPrefix;
  template?: KeyEntry[];
}
export interface SuspenseOptions {}
export interface InfiniteOptions {
  queryParam?: string;
  initialPageParam?: string | number | boolean | null | unknown[] | {};
  nextParam?: ParamPath;
  previousParam?: ParamPath;
  getNextPageParam?: string;
  getPreviousPageParam?: string;
}
export interface CustomOptions {
  importPath: string;
  name?: string;
}
export interface VueQueryOptions {
  output?: PluginOutput;
  hooks?: boolean;
  query?: MethodGroupSetting;
  mutation?: MethodGroupSetting;
  queryKey?: KeyOptions;
  mutationKey?: KeyOptions;
  infinite?: InfiniteSetting;
  customOptions?: CustomOptions;
  returnType?: HookReturnType;
}
