mod case;

use std::collections::HashMap;

use regex::Regex;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::adapter::{EnumValue, MediaType};
use crate::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, EnumMemberNamingRule, IdentNamingRule,
    NamingConfig, NamingOverride, OverrideKind, OverrideMatch,
};
use crate::error::{Error, Result};

pub use case::{
    apply_affix_rule, apply_affix_rule_with_suffix, apply_ident_rule, as_type_name,
    content_type_name, enum_member_name as enum_member_name_with_rule,
    enum_members as enum_members_with_rule, is_identifier_name, property_key, quote, regex_literal,
    schema_type_name, to_case,
};

pub trait Override {
    fn target(&self) -> &OverrideMatch;
}

impl Override for NamingOverride {
    fn target(&self) -> &OverrideMatch {
        &self.target
    }
}

#[derive(Debug, Clone)]
pub struct OverrideSet<O> {
    entries: Vec<(Regex, O)>,
}

impl<O: Override> OverrideSet<O> {
    pub fn new(overrides: Vec<O>, context: &str) -> Result<Self> {
        let entries = overrides
            .into_iter()
            .map(|ovr| {
                let pattern = &ovr.target().pattern;
                let re = Regex::new(pattern).map_err(|e| {
                    Error::config(format!("{context}: invalid regex {pattern:?}: {e}"))
                })?;
                Ok((re, ovr))
            })
            .collect::<Result<_>>()?;
        Ok(Self { entries })
    }

    pub fn for_kind(overrides: Vec<O>, kind: OverrideKind, context: &str) -> Result<Self> {
        if let Some(other) = overrides.iter().find(|ovr| ovr.target().kind != kind) {
            return Err(Error::config(format!(
                "{context}: `kind: \"{}\"` never applies here; these overrides match `kind: \"{}\"`",
                other.target().kind.as_str(),
                kind.as_str()
            )));
        }
        Self::new(overrides, context)
    }

    pub fn matching<'a>(
        &'a self,
        kind: OverrideKind,
        name: &'a str,
    ) -> impl Iterator<Item = &'a O> + 'a {
        self.entries
            .iter()
            .filter(move |(re, ovr)| ovr.target().kind == kind && re.is_match(name))
            .map(|(_, ovr)| ovr)
    }
}

impl<O> Default for OverrideSet<O> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AffixOverride {
    #[serde(rename = "match")]
    pub target: OverrideMatch,
    pub naming: AffixNamingPatch,
}

impl Override for AffixOverride {
    fn target(&self) -> &OverrideMatch {
        &self.target
    }
}

#[derive(Debug)]
pub struct AffixNames {
    rule: AffixNamingRule,
    kind: OverrideKind,
    overrides: OverrideSet<AffixOverride>,
}

impl AffixNames {
    pub fn new(
        rule: AffixNamingRule,
        kind: OverrideKind,
        overrides: Vec<AffixOverride>,
        context: &str,
    ) -> Result<Self> {
        Ok(Self {
            rule,
            kind,
            overrides: OverrideSet::for_kind(overrides, kind, context)?,
        })
    }

    pub fn rule_for(&self, name: &str) -> AffixNamingRule {
        self.overrides
            .matching(self.kind, name)
            .fold(self.rule.clone(), |rule, ovr| rule.apply_patch(&ovr.naming))
    }
}

#[derive(Debug, Clone)]
pub struct Naming {
    config: NamingConfig,
    overrides: OverrideSet<NamingOverride>,
    resolved: HashMap<String, ResolvedSchemaName>,
    collisions: Vec<NameCollision>,
}

type DeclaredNameFn = dyn Fn(&str, &str, &str) -> String + Send + Sync;

pub struct SchemaNamer {
    scope: &'static str,
    name: Box<DeclaredNameFn>,
}

impl SchemaNamer {
    pub fn new(
        scope: &'static str,
        name: impl Fn(&str, &str, &str) -> String + Send + Sync + 'static,
    ) -> Self {
        Self {
            scope,
            name: Box::new(name),
        }
    }
}

type IdentifierKey = (&'static str, String);

fn identifier_keys(
    schema_name: &str,
    base: &str,
    dedupe: &str,
    namers: &[SchemaNamer],
) -> Vec<IdentifierKey> {
    let type_name = as_type_name(&format!("{base}{dedupe}"));
    let camel = to_case(&type_name, CaseStyle::CamelCase);
    let object = case::enum_object_name(&type_name);
    let mut keys = vec![("", type_name), ("", camel), ("", object)];
    keys.extend(
        namers
            .iter()
            .map(|namer| (namer.scope, (namer.name)(schema_name, base, dedupe))),
    );
    keys
}

#[derive(Debug, Clone)]
struct ResolvedSchemaName {
    base: String,
    dedupe: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCollision {
    pub kept: String,
    pub renamed: String,
    pub identifier: String,
    pub assigned: String,
}

impl NameCollision {
    pub fn message(&self) -> String {
        format!(
            "schemas `{}` and `{}` both name the identifier `{}`; `{}` is emitted as `{}`",
            self.kept, self.renamed, self.identifier, self.renamed, self.assigned
        )
    }

    pub fn location(&self) -> String {
        format!("components.schemas[{:?}]", self.renamed)
    }
}

impl Naming {
    pub fn new(config: NamingConfig) -> Result<Self> {
        let overrides = OverrideSet::new(config.overrides.clone(), "naming.overrides")?;
        Ok(Self {
            config,
            overrides,
            resolved: HashMap::new(),
            collisions: Vec::new(),
        })
    }

    pub fn with_schemas<'a>(self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.with_declared_schemas(names, &[])
    }

    pub fn with_declared_schemas<'a>(
        mut self,
        names: impl IntoIterator<Item = &'a str>,
        namers: &[SchemaNamer],
    ) -> Self {
        let mut owners: HashMap<IdentifierKey, &str> = HashMap::new();
        let mut losers = Vec::new();
        for name in names {
            let base = self.natural_schema_base(name);
            let keys = identifier_keys(name, &base, "", namers);
            let clash = keys
                .iter()
                .find_map(|key| owners.get(key).map(|owner| (key.1.clone(), *owner)));
            match clash {
                None => {
                    for key in keys {
                        owners.entry(key).or_insert(name);
                    }
                    self.resolved.insert(
                        name.to_string(),
                        ResolvedSchemaName {
                            base,
                            dedupe: String::new(),
                        },
                    );
                }
                Some((identifier, owner)) => losers.push((name, base, identifier, owner)),
            }
        }
        for (name, base, identifier, owner) in losers {
            let mut counter = 2;
            let dedupe = loop {
                let dedupe = format!("_{counter}");
                let keys = identifier_keys(name, &base, &dedupe, namers);
                if keys.iter().all(|key| !owners.contains_key(key)) {
                    for key in keys {
                        owners.entry(key).or_insert(name);
                    }
                    break dedupe;
                }
                counter += 1;
            };
            self.collisions.push(NameCollision {
                kept: owner.to_string(),
                renamed: name.to_string(),
                identifier,
                assigned: as_type_name(&format!("{base}{dedupe}")),
            });
            self.resolved
                .insert(name.to_string(), ResolvedSchemaName { base, dedupe });
        }
        self
    }

    pub fn collisions(&self) -> &[NameCollision] {
        &self.collisions
    }

    fn natural_schema_base(&self, name: &str) -> String {
        if let Some(rename) = self
            .overrides
            .matching(OverrideKind::SchemaName, name)
            .find_map(|ovr| ovr.rename.as_ref())
        {
            return rename.clone();
        }
        apply_ident_rule(name, &self.schema_rule(name))
    }

    fn resolved_schema(&self, name: &str) -> ResolvedSchemaName {
        self.resolved
            .get(name)
            .cloned()
            .unwrap_or_else(|| ResolvedSchemaName {
                base: self.natural_schema_base(name),
                dedupe: String::new(),
            })
    }

    fn schema_rule(&self, schema_name: &str) -> IdentNamingRule {
        let mut rule = self.config.schema.clone();
        for ovr in self
            .overrides
            .matching(OverrideKind::SchemaName, schema_name)
        {
            if let Some(patch) = &ovr.schema {
                rule = rule.apply_patch(patch);
            }
        }
        rule
    }

    fn enum_member_rule(&self, schema_or_type_hint: &str) -> EnumMemberNamingRule {
        let mut rule = self.config.enum_member.clone();
        for ovr in self
            .overrides
            .matching(OverrideKind::SchemaName, schema_or_type_hint)
        {
            if let Some(patch) = &ovr.enum_member {
                rule = rule.apply_patch(patch);
            }
        }
        rule
    }

    fn operation_rule(&self, operation_id: &str) -> IdentNamingRule {
        let mut rule = self.config.operation.clone();
        for ovr in self
            .overrides
            .matching(OverrideKind::OperationId, operation_id)
        {
            if let Some(patch) = &ovr.operation {
                rule = rule.apply_patch(patch);
            }
        }
        rule
    }

    pub fn schema_type_name(&self, name: &str) -> String {
        as_type_name(&self.schema_value_name(name))
    }

    pub fn schema_value_name(&self, name: &str) -> String {
        let resolved = self.resolved_schema(name);
        format!("{}{}", resolved.base, resolved.dedupe)
    }

    pub fn schema_value_base(&self, name: &str) -> String {
        self.resolved_schema(name).base
    }

    pub fn schema_dedupe_suffix(&self, name: &str) -> String {
        self.resolved_schema(name).dedupe
    }

    pub fn enum_members(
        &self,
        schema_name: &str,
        type_name: &str,
        values: &[EnumValue],
    ) -> Vec<String> {
        case::enum_members(type_name, values, &self.enum_member_rule(schema_name))
    }

    pub fn enum_object_name(&self, type_name: &str) -> String {
        case::enum_object_name(type_name)
    }

    pub fn status_code_name(&self, status: &str) -> String {
        case::status_code_name(status)
    }

    pub fn content_type_name(&self, media_type: &MediaType) -> String {
        case::content_type_name(media_type)
    }

    pub fn operation_type_base(&self, operation_id: &str) -> String {
        if let Some(rename) = self
            .overrides
            .matching(OverrideKind::OperationId, operation_id)
            .find_map(|ovr| ovr.rename.as_ref())
        {
            return rename.clone();
        }
        apply_ident_rule(operation_id, &self.operation_rule(operation_id))
    }
}

impl CaseStyle {
    pub fn convert(self, input: &str) -> String {
        to_case(input, self)
    }
}
