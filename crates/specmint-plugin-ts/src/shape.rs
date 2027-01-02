use std::fmt::Write as _;

use specmint::adapter::EnumValue;

use crate::{OptionalType, nullable_type};

#[derive(Debug, Clone, PartialEq)]
pub enum TsType {
    Keyword(&'static str),
    Literal(EnumValue),
    Member(Box<EnumMember>),
    Reference {
        printed: String,
        target: String,
    },
    Declared {
        printed: String,
        ty: Box<TsType>,
    },
    Nullable(Box<TsType>),
    Array {
        items: Box<TsType>,
        form: ArrayForm,
    },
    Record {
        value: Box<TsType>,
        form: RecordForm,
    },
    Object(Box<ObjectType>),
    Union(Vec<TsType>),
    Intersection(Vec<(TsType, bool)>),
    Tagged(Box<TaggedType>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayForm {
    Generic,
    Suffix,
    Grouped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordForm {
    Generic,
    IndexSignature,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumMember {
    pub type_name: String,
    pub schema: Option<String>,
    pub expression: String,
    pub value: EnumValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectType {
    pub fields: Vec<ObjectField>,
    pub index: Option<TsType>,
    pub interface: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectField {
    pub name: String,
    pub key: String,
    pub optional: bool,
    pub ty: TsType,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaggedType {
    pub base: TsType,
    pub property: String,
    pub key: String,
    pub tag: TsType,
}

impl TsType {
    pub fn nullable(self, nullable: bool) -> Self {
        if nullable {
            Self::Nullable(Box::new(self))
        } else {
            self
        }
    }

    pub(crate) fn print(&self, optional: OptionalType) -> String {
        match self {
            Self::Keyword(keyword) => keyword.to_string(),
            Self::Literal(value) => value.literal(),
            Self::Member(member) => member.expression.clone(),
            Self::Reference { printed, .. } | Self::Declared { printed, .. } => printed.clone(),
            Self::Nullable(inner) => nullable_type(&inner.print(optional), true),
            Self::Array { items, form } => {
                let items = items.print(optional);
                match form {
                    ArrayForm::Generic => format!("Array<{items}>"),
                    ArrayForm::Suffix => format!("{items}[]"),
                    ArrayForm::Grouped => format!("({items})[]"),
                }
            }
            Self::Record { value, form } => {
                let value = value.print(optional);
                match form {
                    RecordForm::Generic => format!("Record<string, {value}>"),
                    RecordForm::IndexSignature => format!("{{ [key: string]: {value} }}"),
                }
            }
            Self::Object(object) => object.print(optional),
            Self::Union(types) => types
                .iter()
                .map(|ty| ty.print(optional))
                .collect::<Vec<_>>()
                .join(" | "),
            Self::Intersection(parts) => parts
                .iter()
                .map(|(ty, grouped)| {
                    let ty = ty.print(optional);
                    if *grouped { format!("({ty})") } else { ty }
                })
                .collect::<Vec<_>>()
                .join(" & "),
            Self::Tagged(tagged) => format!(
                "({} & {{ {}: {} }})",
                tagged.base.print(optional),
                tagged.key,
                tagged.tag.print(optional)
            ),
        }
    }
}

impl ObjectType {
    pub(crate) fn print(&self, optional: OptionalType) -> String {
        let mut body = String::from("{\n");
        for field in &self.fields {
            if let Some(description) = &field.description {
                let _ = writeln!(body, "  /**");
                let _ = writeln!(body, "   * {description}");
                let _ = writeln!(body, "   */");
            }
            let _ = writeln!(
                body,
                "  {};",
                optional.field(&field.key, &field.ty.print(optional), field.optional)
            );
        }
        if let Some(index) = &self.index {
            let _ = writeln!(body, "  [key: string]: {};", index.print(optional));
        }
        body.push('}');
        body
    }
}
