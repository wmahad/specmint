mod case;

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use regex::Regex;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::adapter::{
    EnumValue, MediaType, OperationNode, ParameterLocation, ParsedSpec, operation_location,
};
use crate::config::{
    AffixNamingPatch, AffixNamingRule, CaseStyle, EnumMemberNamingRule, IdentNamingRule,
    NamingConfig, NamingOverride, OverrideKind, OverrideMatch,
};
use crate::error::{Error, Result};

pub use case::{
    apply_affix_rule, apply_affix_rule_with_suffix, apply_ident_rule, as_type_name,
    content_type_name, distinct_names, enum_member_name as enum_member_name_with_rule,
    enum_members as enum_members_with_rule, is_identifier_name, object_key, parses_as_integer,
    prefix_integer_key, property_key, quote, regex_literal, schema_type_name, to_case,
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

    pub fn iter(&self) -> impl Iterator<Item = &O> {
        self.entries.iter().map(|(_, ovr)| ovr)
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
    suffixes: HashMap<Slot, usize>,
    collisions: Vec<NameCollision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Slot {
    Reserved,
    Schema(String),
    Operation { index: usize, part: String },
    OperationTag { tag: Option<String>, part: String },
}

impl Slot {
    pub fn operation(index: usize, part: impl Into<String>) -> Self {
        Self::Operation {
            index,
            part: part.into(),
        }
    }

    pub fn operation_tag(tag: Option<&str>, part: impl Into<String>) -> Self {
        Self::OperationTag {
            tag: tag.map(str::to_string),
            part: part.into(),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Reserved => 0,
            Self::Schema(_) => 1,
            Self::Operation { .. } | Self::OperationTag { .. } => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    SchemaIdentifiers,
    File(String),
    FileNames(String),
    Members(String),
}

impl Scope {
    fn key(&self, name: &str) -> (Self, String) {
        let name = match self {
            Self::FileNames(_) => name.to_ascii_lowercase(),
            Self::SchemaIdentifiers | Self::File(_) | Self::Members(_) => name.to_string(),
        };
        (self.clone(), name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub scope: Scope,
    pub name: String,
    pub slot: Slot,
}

impl Declaration {
    pub fn new(scope: Scope, name: impl Into<String>, slot: Slot) -> Self {
        Self {
            scope,
            name: name.into(),
            slot,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCollision {
    message: String,
    location: String,
    repeats_operation_id: bool,
}

impl NameCollision {
    pub fn repeats_operation_id(&self) -> bool {
        self.repeats_operation_id
    }

    pub fn message(&self) -> String {
        self.message.clone()
    }

    pub fn location(&self) -> String {
        self.location.clone()
    }
}

struct Clash {
    renamed: Slot,
    kept: Slot,
    identifier: String,
    position: usize,
}

const MAX_SUFFIX_ROUNDS: usize = 10_000;

impl Naming {
    pub fn new(config: NamingConfig) -> Result<Self> {
        let overrides = OverrideSet::new(config.overrides.clone(), "naming.overrides")?;
        Ok(Self {
            config,
            overrides,
            suffixes: HashMap::new(),
            collisions: Vec::new(),
        })
    }

    pub fn with_schemas<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        let names: Vec<&str> = names.into_iter().collect();
        self.settle(&names, &[], &mut |_| Ok(Vec::new()))
            .expect("schema identifiers always take a suffix");
        self
    }

    pub fn with_declarations(
        mut self,
        spec: &ParsedSpec,
        mut declare: impl FnMut(&Naming) -> Result<Vec<Declaration>>,
    ) -> Result<Self> {
        let names: Vec<&str> = spec.schemas.keys().map(String::as_str).collect();
        self.settle(&names, &spec.operations, &mut declare)?;
        Ok(self)
    }

    fn schema_identifiers(&self, name: &str) -> impl Iterator<Item = Declaration> {
        let type_name = self.schema_type_name(name);
        let camel = to_case(&type_name, CaseStyle::CamelCase);
        let object = case::enum_object_name(&type_name);
        [type_name, camel, object].into_iter().map(|identifier| {
            Declaration::new(
                Scope::SchemaIdentifiers,
                identifier,
                Slot::Schema(name.to_string()),
            )
        })
    }

    fn settle(
        &mut self,
        schemas: &[&str],
        operations: &[OperationNode],
        declare: &mut dyn FnMut(&Naming) -> Result<Vec<Declaration>>,
    ) -> Result<()> {
        let mut clashes: Vec<Clash> = Vec::new();
        for _ in 0..MAX_SUFFIX_ROUNDS {
            let mut declarations: Vec<Declaration> = schemas
                .iter()
                .flat_map(|name| self.schema_identifiers(name))
                .collect();
            declarations.extend(declare(self)?);
            let slots = by_slot(declarations);
            let round = self.clashes(&slots);
            if round.is_empty() {
                distinct_within_each_slot(&slots, operations)?;
                let mut repeated = HashSet::new();
                self.collisions = clashes
                    .iter()
                    .filter(|clash| {
                        duplicate_operation_id(clash, operations)
                            .is_none_or(|id| repeated.insert(id))
                    })
                    .map(|clash| self.collision(clash, &slots, operations))
                    .collect();
                return Ok(());
            }
            for clash in round {
                let level = self.suffixes.entry(clash.renamed.clone()).or_insert(1);
                *level += 1;
                if !clashes.iter().any(|seen| seen.renamed == clash.renamed) {
                    clashes.push(clash);
                }
            }
        }
        Err(Error::config(
            "cannot give every declaration a distinct name; check the naming options",
        ))
    }

    fn clashes(&self, slots: &IndexMap<Slot, Vec<Declaration>>) -> Vec<Clash> {
        let mut order: Vec<(&Slot, &Vec<Declaration>)> = slots.iter().collect();
        order.sort_by_key(|(slot, _)| (self.suffixes.get(*slot).copied(), slot.rank()));
        let mut owners: HashMap<(Scope, String), &Slot> = HashMap::new();
        let mut clashes = Vec::new();
        for (slot, declarations) in order {
            let clash = declarations.iter().enumerate().find_map(|(position, d)| {
                let owner = owners.get(&d.scope.key(&d.name))?;
                Some(Clash {
                    renamed: slot.clone(),
                    kept: (*owner).clone(),
                    identifier: d.name.clone(),
                    position,
                })
            });
            match clash {
                Some(clash) => clashes.push(clash),
                None => {
                    for d in declarations {
                        owners.insert(d.scope.key(&d.name), slot);
                    }
                }
            }
        }
        clashes
    }

    fn collision(
        &self,
        clash: &Clash,
        slots: &IndexMap<Slot, Vec<Declaration>>,
        operations: &[OperationNode],
    ) -> NameCollision {
        let identifier = &clash.identifier;
        let assigned = match &clash.renamed {
            Slot::Schema(name) => self.schema_type_name(name),
            slot => slots
                .get(slot)
                .and_then(|declarations| declarations.get(clash.position))
                .map(|declaration| declaration.name.clone())
                .unwrap_or_else(|| identifier.clone()),
        };
        let (originals, renamed) = match (&clash.kept, &clash.renamed) {
            (Slot::Schema(kept), Slot::Schema(renamed)) => (
                format!("schemas `{kept}` and `{renamed}`"),
                format!("`{renamed}`"),
            ),
            (kept, renamed) => (
                format!(
                    "{} and {}",
                    origin(kept, identifier, operations),
                    origin(renamed, identifier, operations)
                ),
                "the latter".to_string(),
            ),
        };
        let location = match &clash.renamed {
            Slot::Schema(name) => format!("components.schemas[{name:?}]"),
            Slot::Operation { index, .. } => operations
                .get(*index)
                .map(|op| operation_location(&op.path, &op.method))
                .unwrap_or_default(),
            Slot::OperationTag { tag, .. } => operations
                .iter()
                .find(|op| op.tags.first() == tag.as_ref())
                .map(|op| operation_location(&op.path, &op.method))
                .unwrap_or_default(),
            Slot::Reserved => String::new(),
        };
        let repeated = duplicate_operation_id(clash, operations);
        let message = match repeated {
            Some(id) => format!(
                "several operations have the operationId `{id}`, so the names of the later ones get a number, such as `{assigned}`"
            ),
            None => format!(
                "{originals} both name the identifier `{identifier}`; {renamed} is emitted as `{assigned}`"
            ),
        };
        NameCollision {
            message,
            location,
            repeats_operation_id: repeated.is_some(),
        }
    }

    pub fn dedupe(&self, slot: &Slot) -> String {
        self.suffixes
            .get(slot)
            .map(|level| format!("_{level}"))
            .unwrap_or_default()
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

    fn enum_member_rule(&self, schema_or_type_hint: &str) -> Option<EnumMemberNamingRule> {
        self.overrides
            .matching(OverrideKind::SchemaName, schema_or_type_hint)
            .filter_map(|ovr| ovr.enum_member.as_ref())
            .fold(self.config.enum_member.clone(), |rule, patch| {
                Some(rule.unwrap_or_default().apply_patch(patch))
            })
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
        format!(
            "{}{}",
            self.schema_value_base(name),
            self.schema_dedupe_suffix(name)
        )
    }

    pub fn schema_value_base(&self, name: &str) -> String {
        self.natural_schema_base(name)
    }

    pub fn schema_dedupe_suffix(&self, name: &str) -> String {
        self.dedupe(&Slot::Schema(name.to_string()))
    }

    pub fn enum_members(
        &self,
        schema_name: &str,
        type_name: &str,
        values: &[EnumValue],
    ) -> Option<Vec<String>> {
        self.enum_member_rule(schema_name)
            .map(|rule| case::enum_members(type_name, values, &rule))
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

    pub fn parameter_type_base(
        &self,
        operation_id: &str,
        location: ParameterLocation,
        parameter: &str,
    ) -> String {
        format!(
            "{}{}{}",
            self.operation_type_base(operation_id),
            location.type_word(),
            to_case(parameter, CaseStyle::PascalCase)
        )
    }

    pub fn error_type_base(&self, operation_id: &str) -> String {
        format!("{}Error", self.operation_type_base(operation_id))
    }
}

impl CaseStyle {
    pub fn convert(self, input: &str) -> String {
        to_case(input, self)
    }
}

fn by_slot(declarations: Vec<Declaration>) -> IndexMap<Slot, Vec<Declaration>> {
    let mut slots: IndexMap<Slot, Vec<Declaration>> = IndexMap::new();
    for declaration in declarations {
        slots
            .entry(declaration.slot.clone())
            .or_default()
            .push(declaration);
    }
    slots
}

fn distinct_within_each_slot(
    slots: &IndexMap<Slot, Vec<Declaration>>,
    operations: &[OperationNode],
) -> Result<()> {
    for (slot, declarations) in slots {
        if *slot == Slot::Reserved {
            continue;
        }
        let mut seen = HashSet::new();
        for declaration in declarations {
            if declaration.scope != Scope::SchemaIdentifiers
                && !seen.insert(declaration.scope.key(&declaration.name))
            {
                return Err(Error::config(format!(
                    "the naming options give {} two declarations named `{}` in one file; give them different prefixes, suffixes or cases",
                    origin(slot, &declaration.name, operations),
                    declaration.name
                )));
            }
        }
    }
    Ok(())
}

fn duplicate_operation_id<'a>(clash: &Clash, operations: &'a [OperationNode]) -> Option<&'a str> {
    let (Slot::Operation { index: kept, .. }, Slot::Operation { index: renamed, .. }) =
        (&clash.kept, &clash.renamed)
    else {
        return None;
    };
    let id = |index: &usize| operations.get(*index).map(|op| op.operation_id.as_str());
    id(renamed).filter(|renamed_id| kept != renamed && id(kept) == Some(*renamed_id))
}

fn origin(slot: &Slot, identifier: &str, operations: &[OperationNode]) -> String {
    match slot {
        Slot::Reserved => format!("the generated code's own `{identifier}`"),
        Slot::Schema(name) => format!("schema `{name}`"),
        Slot::Operation { index, part } => {
            let id = operations
                .get(*index)
                .map(|op| op.operation_id.as_str())
                .unwrap_or_default();
            format!("the {part} of operation `{id}`")
        }
        Slot::OperationTag {
            tag: Some(tag),
            part,
        } => format!("the {part} of tag `{tag}`"),
        Slot::OperationTag { tag: None, part } => {
            format!("the {part} of the operations without a tag")
        }
    }
}
