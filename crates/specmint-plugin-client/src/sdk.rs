use std::fmt::Write as _;

use schemars::JsonSchema;
use serde::Deserialize;

use specmint::config::{AffixNamingPatch, AffixNamingRule, CaseStyle};
use specmint::error::{Error, Result};
use specmint::naming::{Naming, Slot, apply_affix_rule_with_suffix, quote, to_case};

use crate::BARREL_NAME;

const UNTAGGED: &str = "ApiClient";

const DEFAULT_NAME: &str = "sdk";

pub(crate) const MEMBERS: [&str; 2] = ["constructor", "client"];

pub(crate) const GLOBALS: [&str; 3] = ["Blob", "Promise", "Record"];

pub(crate) const CLASS_TYPES: [&str; 2] = ["ClientConfig", "ClientInstance"];

pub(crate) const CREATE_CLIENT: &str = "createClient";

pub(crate) const DEFAULT_CONFIG: &str = "defaultConfig";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SdkMode {
    #[default]
    Tag,
    Flat,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SdkOptions {
    #[serde(default)]
    pub mode: SdkMode,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub naming: SdkNaming,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SdkNaming {
    #[serde(default)]
    pub class_name: AffixNamingPatch,
    #[serde(default)]
    pub group_name: AffixNamingPatch,
    #[serde(default)]
    pub property_name: AffixNamingPatch,
}

fn rule(case: CaseStyle, suffix: &str, patch: &AffixNamingPatch) -> AffixNamingRule {
    AffixNamingRule {
        case,
        prefix: String::new(),
        suffix: suffix.to_string(),
    }
    .apply_patch(patch)
}

fn file_stem(class: &str, dedupe: &str) -> String {
    let stem = to_case(class, CaseStyle::CamelCase);
    format!("{}{dedupe}", if stem.is_empty() { class } else { &stem })
}

impl SdkOptions {
    fn class_name(&self, name: &str, dedupe: &str) -> String {
        let rule = rule(CaseStyle::PascalCase, "", &self.naming.class_name);
        apply_affix_rule_with_suffix(name, dedupe, &rule)
    }

    fn group_class(&self, tag: Option<&str>, dedupe: &str) -> String {
        let rule = rule(CaseStyle::PascalCase, "Client", &self.naming.group_name);
        match tag {
            Some(tag) => apply_affix_rule_with_suffix(tag, dedupe, &rule),
            None => self.class_name(UNTAGGED, dedupe),
        }
    }

    pub(crate) fn property(&self, tag: Option<&str>, dedupe: &str) -> String {
        let rule = rule(CaseStyle::CamelCase, "", &self.naming.property_name);
        apply_affix_rule_with_suffix(tag.unwrap_or(UNTAGGED), dedupe, &rule)
    }

    pub(crate) fn root(&self) -> Option<SdkClass> {
        let name = match (&self.name, self.mode) {
            (Some(name), _) => name,
            (None, SdkMode::Flat) => DEFAULT_NAME,
            (None, SdkMode::Tag) => return None,
        };
        let name = self.class_name(name, "");
        Some(SdkClass {
            stem: file_stem(&name, ""),
            name,
            slot: Slot::Reserved,
        })
    }

    pub(crate) fn check(&self, taken: &[&str], in_folder: bool) -> Result<()> {
        if self
            .name
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(Error::config(
                "plugins.client.sdk.name is empty; name the root class, or leave name out",
            ));
        }
        let Some(root) = self.root() else {
            return Ok(());
        };
        if taken.contains(&root.name.as_str()) {
            return Err(Error::config(format!(
                "plugins.client.sdk.name gives the class `{}`, a name the generated client already uses; pick another name",
                root.name
            )));
        }
        if in_folder && root.stem == BARREL_NAME {
            return Err(Error::config(format!(
                "plugins.client.sdk.name gives the file `{BARREL_NAME}.ts`, which the client's barrel takes; pick another name"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SdkClass {
    pub name: String,
    pub stem: String,
    pub slot: Slot,
}

pub(crate) struct TagGroup<'a> {
    pub tags: Vec<&'a str>,
    base: String,
}

impl<'a> TagGroup<'a> {
    pub fn tag(&self) -> Option<&'a str> {
        self.tags.first().copied()
    }

    pub fn class(&self, sdk: &SdkOptions, naming: &Naming) -> SdkClass {
        let slot = Slot::operation_tag(self.tag(), "SDK class");
        let dedupe = naming.dedupe(&slot);
        SdkClass {
            name: sdk.group_class(self.tag(), &dedupe),
            stem: file_stem(&self.base, &dedupe),
            slot,
        }
    }

    pub fn property_slot(&self) -> Slot {
        Slot::operation_tag(self.tag(), "SDK property")
    }
}

pub(crate) fn tag_groups<'a, T>(
    sdk: &SdkOptions,
    operations: impl IntoIterator<Item = (T, Option<&'a str>)>,
) -> Vec<(TagGroup<'a>, Vec<T>)> {
    let mut groups: Vec<(TagGroup<'a>, Vec<T>)> = Vec::new();
    let mut untagged = Vec::new();
    for (operation, tag) in operations {
        let Some(tag) = tag else {
            untagged.push(operation);
            continue;
        };
        let base = sdk.group_class(Some(tag), "");
        match groups.iter_mut().find(|(group, _)| group.base == base) {
            Some((group, members)) => {
                if !group.tags.contains(&tag) {
                    group.tags.push(tag);
                }
                members.push(operation);
            }
            None => groups.push((
                TagGroup {
                    tags: vec![tag],
                    base,
                },
                vec![operation],
            )),
        }
    }
    if !untagged.is_empty() {
        let group = TagGroup {
            tags: Vec::new(),
            base: sdk.group_class(None, ""),
        };
        groups.push((group, untagged));
    }
    groups
}

pub(crate) fn render_class(name: &str, has_defaults: bool, methods: &[String]) -> String {
    if methods.is_empty() {
        return format!(
            "export class {name} {{\n  constructor(_config: ClientConfig = {{}}) {{}}\n}}\n"
        );
    }
    let config = if has_defaults {
        format!("{{ ...{DEFAULT_CONFIG}, ...config }}")
    } else {
        "config".to_string()
    };
    let mut out = format!(
        "export class {name} {{\n  private readonly client: ClientInstance;\n\n  constructor(config: ClientConfig = {{}}) {{\n    this.client = {CREATE_CLIENT}({config});\n  }}\n"
    );
    for method in methods {
        out.push('\n');
        for line in method.lines() {
            if line.is_empty() {
                out.push('\n');
            } else {
                let _ = writeln!(out, "  {line}");
            }
        }
    }
    out.push_str("}\n");
    out
}

pub(crate) struct RootMember {
    pub property: String,
    pub class: String,
    pub module: String,
}

pub(crate) fn render_root(name: &str, runtime: &str, members: &[RootMember]) -> String {
    let mut out = format!("import type {{ ClientConfig }} from {};\n", quote(runtime));
    for RootMember { class, module, .. } in members {
        let _ = writeln!(out, "import {{ {class} }} from {};", quote(module));
    }
    let _ = writeln!(out, "\nexport class {name} {{");
    if members.is_empty() {
        out.push_str("  constructor(_config: ClientConfig = {}) {}\n}\n");
        return out;
    }
    for RootMember {
        property, class, ..
    } in members
    {
        let _ = writeln!(out, "  readonly {property}: {class};");
    }
    out.push_str("\n  constructor(config: ClientConfig = {}) {\n");
    for RootMember {
        property, class, ..
    } in members
    {
        let _ = writeln!(out, "    this.{property} = new {class}(config);");
    }
    out.push_str("  }\n}\n");
    out
}
