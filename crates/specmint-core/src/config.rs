use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::adapter::{PrimitiveKind, SpecFilter};
use crate::error::{Error, Result};
use crate::input::Input;
use crate::passes::{Formatter, Linter, PassTool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerateMode {
    Full,
    Types,
}

impl GenerateMode {
    pub fn parse(value: &str) -> std::result::Result<Self, String> {
        match value {
            "full" => Ok(Self::Full),
            "types" => Ok(Self::Types),
            other => Err(format!("unknown mode `{other}` (expected full or types)")),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub root: Option<PathBuf>,
    pub input: Input,
    #[serde(default)]
    pub cache: CacheConfig,
    pub output: OutputConfig,
    #[serde(default)]
    pub adapter: AdapterConfig,
    #[serde(default)]
    pub naming: NamingConfig,
    #[serde(default)]
    pub include: Vec<Filter>,
    #[serde(default)]
    pub exclude: Vec<Filter>,
    #[serde(default)]
    pub plugins: PluginsConfig,
}

fn default_root(config_dir: &Path) -> PathBuf {
    match config_dir.file_name().and_then(|name| name.to_str()) {
        Some(".config" | "configs") => config_dir.parent().unwrap_or(config_dir).to_path_buf(),
        _ => config_dir.to_path_buf(),
    }
}

fn without_current_dir(path: &Path) -> PathBuf {
    path.components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect()
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CacheConfig {
    #[serde(default = "default_cache_dir")]
    pub dir: PathBuf,
    #[serde(default = "default_true")]
    pub use_etag: bool,
    #[serde(default = "default_true")]
    pub use_content_hash: bool,
}

fn default_cache_dir() -> PathBuf {
    PathBuf::from(".cache/openapi")
}

fn default_true() -> bool {
    true
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            dir: default_cache_dir(),
            use_etag: true,
            use_content_hash: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OutputConfig {
    pub path: PathBuf,
    #[serde(default)]
    pub clean: bool,
    #[serde(flatten)]
    pub banner_and_footer: BannerAndFooter,
    #[serde(default)]
    pub default_banner: DefaultBanner,
    #[serde(default)]
    pub extension: ExtensionMap,
    #[serde(default)]
    pub format: FormatSetting,
    #[serde(default)]
    pub lint: LintSetting,
    #[serde(default)]
    pub post_generate: Vec<PostGenerateCommand>,
    #[serde(default)]
    pub barrel: RootBarrel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolSetting<T> {
    #[default]
    Off,
    Auto,
    Use(T),
}

pub type FormatSetting = ToolSetting<Formatter>;

pub type LintSetting = ToolSetting<Linter>;

impl<'de, T: PassTool> Deserialize<'de> for ToolSetting<T> {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let expected = || {
            let names: Vec<String> = T::ALL
                .iter()
                .map(|tool| format!("\"{}\"", tool.name()))
                .collect();
            format!("\"auto\", {} or false", names.join(", "))
        };
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Bool(false) => Ok(Self::Off),
            serde_json::Value::String(name) if name == "auto" => Ok(Self::Auto),
            serde_json::Value::String(name) => T::ALL
                .iter()
                .find(|tool| tool.name() == name)
                .map(|tool| Self::Use(*tool))
                .ok_or_else(|| {
                    serde::de::Error::custom(format!("expected {}, got {name:?}", expected()))
                }),
            other => Err(serde::de::Error::custom(format!(
                "expected {}, got {other}",
                expected()
            ))),
        }
    }
}

impl<T: PassTool> JsonSchema for ToolSetting<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::SETTING.into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut values: Vec<serde_json::Value> = vec!["auto".into()];
        values.extend(T::ALL.iter().map(|tool| tool.name().into()));
        values.push(false.into());
        schemars::json_schema!({ "enum": values, "default": false })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PostGenerateCommand {
    Command(String),
    Named(NamedCommand),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedCommand {
    #[serde(default)]
    pub name: Option<String>,
    pub command: String,
}

impl PostGenerateCommand {
    pub fn command(&self) -> &str {
        match self {
            Self::Command(command) | Self::Named(NamedCommand { command, .. }) => command,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Named(NamedCommand {
                name: Some(name), ..
            }) => name,
            _ => self.command(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum BarrelType {
    Named,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RootBarrelOptions {
    #[serde(rename = "type")]
    pub barrel_type: BarrelType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RootBarrel(pub Option<BarrelType>);

fn false_or<'de, D, T>(deserializer: D, shape: &str) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(false) => Ok(None),
        raw @ serde_json::Value::Object(_) => serde_json::from_value(raw)
            .map(Some)
            .map_err(serde::de::Error::custom),
        other => Err(serde::de::Error::custom(format!(
            "expected false or {shape}, got {other}"
        ))),
    }
}

fn false_or_schema<T: JsonSchema>(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let options = generator.subschema_for::<T>();
    schemars::json_schema!({ "anyOf": [{ "const": false }, options] })
}

impl<'de> Deserialize<'de> for RootBarrel {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let options =
            false_or::<D, RootBarrelOptions>(deserializer, "{ \"type\": \"named\" | \"all\" }")?;
        Ok(Self(options.map(|options| options.barrel_type)))
    }
}

impl JsonSchema for RootBarrel {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "RootBarrel".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut schema = false_or_schema::<RootBarrelOptions>(generator);
        schema.insert("default".to_string(), false.into());
        schema
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PluginBarrelOptions {
    #[serde(rename = "type")]
    pub barrel_type: BarrelType,
    #[serde(default)]
    pub nested: bool,
    #[serde(default)]
    pub namespace: bool,
}

impl PluginBarrelOptions {
    pub fn flat(barrel_type: BarrelType) -> Self {
        Self {
            barrel_type,
            nested: false,
            namespace: false,
        }
    }

    pub fn is_nested(&self) -> bool {
        self.nested || self.namespace
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginBarrel {
    Off,
    On(PluginBarrelOptions),
}

impl<'de> Deserialize<'de> for PluginBarrel {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let options = false_or(
            deserializer,
            "{ \"type\": \"named\" | \"all\", \"nested\"?: boolean, \"namespace\"?: boolean }",
        )?;
        Ok(options.map_or(Self::Off, Self::On))
    }
}

impl JsonSchema for PluginBarrel {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PluginBarrel".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        false_or_schema::<PluginBarrelOptions>(generator)
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExtensionMap {
    #[serde(rename = ".ts", default)]
    pub ts: ImportExtension,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImportExtension {
    #[default]
    None,
    Js,
    Ts,
}

impl ImportExtension {
    const ALL: [Self; 3] = [Self::None, Self::Js, Self::Ts];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Js => ".js",
            Self::Ts => ".ts",
        }
    }
}

impl<'de> Deserialize<'de> for ImportExtension {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::ALL
            .into_iter()
            .find(|extension| extension.as_str() == value)
            .ok_or_else(|| {
                serde::de::Error::custom(format!(
                    "expected \"\", \".js\" or \".ts\", got {value:?}"
                ))
            })
    }
}

impl JsonSchema for ImportExtension {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ImportExtension".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let values: Vec<&str> = Self::ALL.into_iter().map(Self::as_str).collect();
        schemars::json_schema!({ "enum": values, "default": Self::default().as_str() })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BannerAndFooter {
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
}

impl BannerAndFooter {
    pub fn or(self, fallback: &Self) -> Self {
        Self {
            banner: self.banner.or_else(|| fallback.banner.clone()),
            footer: self.footer.or_else(|| fallback.footer.clone()),
        }
    }
}

impl OutputConfig {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            clean: false,
            banner_and_footer: BannerAndFooter::default(),
            default_banner: DefaultBanner::default(),
            extension: ExtensionMap::default(),
            format: FormatSetting::default(),
            lint: LintSetting::default(),
            post_generate: Vec::new(),
            barrel: RootBarrel::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DefaultBanner {
    #[default]
    Simple,
    Full,
    Off,
}

impl<'de> Deserialize<'de> for DefaultBanner {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(name) if name == "simple" => Ok(Self::Simple),
            serde_json::Value::String(name) if name == "full" => Ok(Self::Full),
            serde_json::Value::Bool(false) => Ok(Self::Off),
            other => Err(serde::de::Error::custom(format!(
                "expected \"simple\", \"full\" or false, got {other}"
            ))),
        }
    }
}

impl JsonSchema for DefaultBanner {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "DefaultBanner".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "enum": ["simple", "full", false], "default": "simple" })
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AdapterConfig {
    #[serde(default)]
    pub validate: Validation,
    #[serde(default)]
    pub discriminator: DiscriminatorMode,
    #[serde(default)]
    pub date_type: DateType,
    #[serde(default)]
    pub integer_type: IntegerType,
    #[serde(default)]
    pub unknown_type: UnknownType,
    #[serde(default)]
    pub empty_schema_type: Option<UnknownType>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub server: Option<ServerSelection>,
    #[serde(default)]
    pub enums: EnumPlacement,
    #[serde(default)]
    pub path_params_casing: Option<PathParamsCasing>,
}

impl AdapterConfig {
    pub fn type_mapping(&self) -> TypeMapping {
        TypeMapping {
            date: self.date_type,
            integer: self.integer_type,
            unknown: self.unknown_type,
            empty_schema: self.empty_schema_type.unwrap_or(self.unknown_type),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DateType {
    #[default]
    String,
    Date,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum IntegerType {
    #[default]
    Number,
    Bigint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum UnknownType {
    #[default]
    Unknown,
    Any,
}

impl UnknownType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Any => "any",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum EnumPlacement {
    #[default]
    Inline,
    Root,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PathParamsCasing {
    Camelcase,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ServerSelection {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapped {
    Date,
    Bigint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TypeMapping {
    pub date: DateType,
    pub integer: IntegerType,
    pub unknown: UnknownType,
    pub empty_schema: UnknownType,
}

impl TypeMapping {
    pub fn mapped(&self, primitive: PrimitiveKind, format: Option<&str>) -> Option<Mapped> {
        match (primitive, format) {
            (PrimitiveKind::String, Some("date-time")) if self.date == DateType::Date => {
                Some(Mapped::Date)
            }
            (PrimitiveKind::Integer, Some("int64" | "uint64"))
                if self.integer == IntegerType::Bigint =>
            {
                Some(Mapped::Bigint)
            }
            _ => None,
        }
    }

    pub fn of(&self, schema: &crate::adapter::SchemaNode) -> Option<Mapped> {
        match schema {
            crate::adapter::SchemaNode::Primitive {
                primitive, format, ..
            } => self.mapped(*primitive, format.as_deref()),
            _ => None,
        }
    }

    pub fn revives(&self) -> bool {
        self.date == DateType::Date || self.integer == IntegerType::Bigint
    }

    pub fn uses_bigint(&self, spec: &crate::adapter::ParsedSpec) -> bool {
        self.integer == IntegerType::Bigint
            && spec.any_schema(&|schema| self.of(schema) == Some(Mapped::Bigint))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum DiscriminatorMode {
    #[default]
    Preserve,
    Propagate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Validation {
    Off,
    #[default]
    Warn,
    Strict,
}

impl<'de> Deserialize<'de> for Validation {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Bool(true) => Ok(Self::Warn),
            serde_json::Value::Bool(false) => Ok(Self::Off),
            serde_json::Value::String(s) if s == "strict" => Ok(Self::Strict),
            other => Err(serde::de::Error::custom(format!(
                "expected true, false or \"strict\", got {other}"
            ))),
        }
    }
}

impl JsonSchema for Validation {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Validation".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [{ "type": "boolean" }, { "const": "strict" }],
            "default": true
        })
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NamingConfig {
    #[serde(default = "IdentNamingRule::schema_default")]
    pub schema: IdentNamingRule,
    #[serde(default)]
    pub enum_member: Option<EnumMemberNamingRule>,
    #[serde(default = "IdentNamingRule::operation_default")]
    pub operation: IdentNamingRule,
    #[serde(default)]
    pub overrides: Vec<NamingOverride>,
}

fn default_pascal() -> CaseStyle {
    CaseStyle::PascalCase
}

impl Default for NamingConfig {
    fn default() -> Self {
        Self {
            schema: IdentNamingRule::schema_default(),
            enum_member: None,
            operation: IdentNamingRule::operation_default(),
            overrides: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IdentNamingRule {
    #[serde(default = "default_pascal")]
    pub case: CaseStyle,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default = "default_true")]
    pub preserve_valid_identifier: bool,
}

impl Default for IdentNamingRule {
    fn default() -> Self {
        Self::schema_default()
    }
}

impl IdentNamingRule {
    pub fn schema_default() -> Self {
        Self {
            case: CaseStyle::PascalCase,
            prefix: String::new(),
            suffix: String::new(),
            preserve_valid_identifier: true,
        }
    }

    pub fn operation_default() -> Self {
        Self {
            case: CaseStyle::PascalCase,
            prefix: String::new(),
            suffix: String::new(),
            preserve_valid_identifier: false,
        }
    }

    pub fn apply_patch(&self, patch: &IdentNamingPatch) -> Self {
        Self {
            case: patch.case.unwrap_or(self.case),
            prefix: patch.prefix.clone().unwrap_or_else(|| self.prefix.clone()),
            suffix: patch.suffix.clone().unwrap_or_else(|| self.suffix.clone()),
            preserve_valid_identifier: patch
                .preserve_valid_identifier
                .unwrap_or(self.preserve_valid_identifier),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AffixNamingRule {
    #[serde(default)]
    pub case: CaseStyle,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

impl Default for AffixNamingRule {
    fn default() -> Self {
        Self {
            case: CaseStyle::PascalCase,
            prefix: String::new(),
            suffix: String::new(),
        }
    }
}

impl AffixNamingRule {
    pub fn apply_patch(&self, patch: &AffixNamingPatch) -> Self {
        Self {
            case: patch.case.unwrap_or(self.case),
            prefix: patch.prefix.clone().unwrap_or_else(|| self.prefix.clone()),
            suffix: patch.suffix.clone().unwrap_or_else(|| self.suffix.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum EnumMemberStrategy {
    #[default]
    KubbCompat,
    Case,
    Preserve,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnumMemberNamingRule {
    #[serde(default)]
    pub strategy: EnumMemberStrategy,
    #[serde(default = "default_pascal")]
    pub case: CaseStyle,
    #[serde(default = "default_true")]
    pub digit_prefix: bool,
    #[serde(default = "default_true")]
    pub preserve_screaming_snake: bool,
    #[serde(default = "default_true")]
    pub preserve_all_caps: bool,
}

impl Default for EnumMemberNamingRule {
    fn default() -> Self {
        Self {
            strategy: EnumMemberStrategy::KubbCompat,
            case: CaseStyle::PascalCase,
            digit_prefix: true,
            preserve_screaming_snake: true,
            preserve_all_caps: true,
        }
    }
}

impl EnumMemberNamingRule {
    pub fn apply_patch(&self, patch: &EnumMemberNamingPatch) -> Self {
        Self {
            strategy: patch.strategy.unwrap_or(self.strategy),
            case: patch.case.unwrap_or(self.case),
            digit_prefix: patch.digit_prefix.unwrap_or(self.digit_prefix),
            preserve_screaming_snake: patch
                .preserve_screaming_snake
                .unwrap_or(self.preserve_screaming_snake),
            preserve_all_caps: patch.preserve_all_caps.unwrap_or(self.preserve_all_caps),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "PascalCase")]
pub enum CaseStyle {
    #[default]
    PascalCase,
    CamelCase,
    SnakeCase,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NamingOverride {
    #[serde(rename = "match")]
    pub target: OverrideMatch,
    #[serde(default)]
    pub rename: Option<String>,
    #[serde(default)]
    pub schema: Option<IdentNamingPatch>,
    #[serde(default)]
    pub enum_member: Option<EnumMemberNamingPatch>,
    #[serde(default)]
    pub operation: Option<IdentNamingPatch>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IdentNamingPatch {
    pub case: Option<CaseStyle>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub preserve_valid_identifier: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AffixNamingPatch {
    pub case: Option<CaseStyle>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnumMemberNamingPatch {
    pub strategy: Option<EnumMemberStrategy>,
    pub case: Option<CaseStyle>,
    pub digit_prefix: Option<bool>,
    pub preserve_screaming_snake: Option<bool>,
    pub preserve_all_caps: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OverrideMatch {
    pub kind: OverrideKind,
    pub pattern: String,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OverrideKind {
    SchemaName,
    OperationId,
}

impl OverrideKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SchemaName => "schemaName",
            Self::OperationId => "operationId",
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Filter {
    #[serde(rename = "type")]
    pub filter_type: FilterType,
    pub pattern: String,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FilterType {
    Tag,
    OperationId,
    Path,
    Method,
    ContentType,
    SchemaName,
}

#[derive(Debug, Clone, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PluginOutput {
    pub path: String,
    #[serde(flatten)]
    pub banner_and_footer: BannerAndFooter,
    #[serde(default)]
    pub barrel: Option<PluginBarrel>,
}

impl PluginOutput {
    pub fn new(path: &str) -> Self {
        Self {
            path: path.into(),
            banner_and_footer: BannerAndFooter::default(),
            barrel: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct PluginsConfig(BTreeMap<String, serde_json::Value>);

impl JsonSchema for PluginsConfig {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PluginsConfig".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "object" })
    }
}

impl PluginsConfig {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn section_or_default<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        Ok(self.section(name)?.unwrap_or_default())
    }

    pub fn output(&self, name: &str) -> Result<Option<PluginOutput>> {
        #[derive(Deserialize)]
        struct OutputOnly {
            #[serde(default)]
            output: Option<PluginOutput>,
        }
        Ok(self
            .section::<OutputOnly>(name)?
            .and_then(|section| section.output))
    }

    pub fn is_on(&self, name: &str) -> bool {
        self.0
            .get(name)
            .is_some_and(|raw| raw != &serde_json::Value::Bool(false))
    }

    pub fn section<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let raw = match self.0.get(name) {
            None | Some(serde_json::Value::Bool(false)) => return Ok(None),
            Some(serde_json::Value::Bool(true)) => serde_json::json!({}),
            Some(raw @ serde_json::Value::Object(_)) => raw.clone(),
            Some(other) => {
                return Err(Error::config(format!(
                    "plugins.{name}: expected true, false or an options object, got {other}"
                )));
            }
        };
        serde_path_to_error::deserialize(raw)
            .map(Some)
            .map_err(|e| {
                let path = e.path().to_string();
                let at = if path == "." {
                    String::new()
                } else {
                    format!(".{path}")
                };
                Error::config(format!("plugins.{name}{at}: {}", e.inner()))
            })
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| Error::config(format!("failed to read {}: {e}", path.display())))?;
        let cfg: Self = serde_json::from_str(&raw)?;
        cfg.finish()
    }

    pub fn from_json_str(raw: &str) -> Result<Self> {
        let cfg: Self = serde_json::from_str(raw)?;
        cfg.finish()
    }

    pub fn for_plugins(raw: serde_json::Value) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PluginsOnly {
            #[serde(default)]
            adapter: AdapterConfig,
            #[serde(default)]
            naming: NamingConfig,
            #[serde(default)]
            plugins: PluginsConfig,
        }
        let raw: PluginsOnly = serde_json::from_value(raw)?;
        let cfg = Self {
            name: None,
            root: None,
            input: Input::Object(serde_json::Map::new()),
            cache: CacheConfig::default(),
            output: OutputConfig::new(PathBuf::new()),
            adapter: raw.adapter,
            naming: raw.naming,
            include: Vec::new(),
            exclude: Vec::new(),
            plugins: raw.plugins,
        };
        cfg.validate_naming()?;
        Ok(cfg)
    }

    fn finish(self) -> Result<Self> {
        self.validate_naming()?;
        Ok(self)
    }

    pub fn resolve_paths(&mut self, config_dir: &Path) {
        let base = match &self.root {
            Some(root) => config_dir.join(root),
            None => default_root(config_dir),
        };
        let resolve = |path: &Path| without_current_dir(&base.join(path));
        if let Input::Path(path) = &self.input {
            self.input = Input::Path(resolve(path));
        }
        self.output.path = resolve(&self.output.path);
        self.cache.dir = resolve(&self.cache.dir);
        self.root = Some(without_current_dir(&base));
    }

    pub fn spec_filter(&self) -> Result<SpecFilter> {
        SpecFilter::new(&self.include, &self.exclude)
    }

    fn validate_naming(&self) -> Result<()> {
        for (index, ovr) in self.naming.overrides.iter().enumerate() {
            Regex::new(&ovr.target.pattern).map_err(|e| {
                Error::config(format!(
                    "naming.overrides[{index}].match.pattern: invalid regex {:?}: {e}",
                    ovr.target.pattern
                ))
            })?;
        }
        Ok(())
    }
}
