use heck::ToSnakeCase;

pub struct NameRule {
    pub names: &'static [&'static str],
    pub suffixes: &'static [&'static str],
    pub string: &'static str,
    pub number: Option<&'static str>,
}

const fn rule(
    names: &'static [&'static str],
    suffixes: &'static [&'static str],
    string: &'static str,
) -> NameRule {
    NameRule {
        names,
        suffixes,
        string,
        number: None,
    }
}

pub static NAME_RULES: &[NameRule] = &[
    rule(
        &["email", "email_address"],
        &["email", "email_address"],
        "faker.internet.email()",
    ),
    rule(&["uuid"], &["uuid"], "faker.string.uuid()"),
    rule(
        &["url", "uri", "href", "website", "homepage"],
        &["url", "uri", "href"],
        "faker.internet.url()",
    ),
    rule(
        &[
            "phone",
            "telephone",
            "mobile",
            "fax",
            "phone_number",
            "mobile_number",
        ],
        &["phone", "telephone", "phone_number"],
        "faker.phone.number()",
    ),
    rule(
        &["first_name", "given_name"],
        &["first_name"],
        "faker.person.firstName()",
    ),
    rule(
        &["last_name", "family_name", "surname"],
        &["last_name"],
        "faker.person.lastName()",
    ),
    rule(&["full_name"], &["full_name"], "faker.person.fullName()"),
    rule(&["username", "user_name"], &[], "faker.internet.username()"),
    rule(&["job_title"], &["job_title"], "faker.person.jobTitle()"),
    rule(
        &[
            "company",
            "company_name",
            "organization_name",
            "organisation_name",
        ],
        &[],
        "faker.company.name()",
    ),
    rule(
        &["postal_code", "zip", "zip_code", "postcode"],
        &["postal_code"],
        "faker.location.zipCode()",
    ),
    rule(&["city"], &["city"], "faker.location.city()"),
    rule(&["country"], &[], "faker.location.country()"),
    rule(
        &["country_code"],
        &["country_code"],
        "faker.location.countryCode()",
    ),
    NameRule {
        names: &["latitude", "lat"],
        suffixes: &[],
        string: "faker.location.latitude().toString()",
        number: Some("faker.location.latitude()"),
    },
    NameRule {
        names: &["longitude", "lng", "lon"],
        suffixes: &[],
        string: "faker.location.longitude().toString()",
        number: Some("faker.location.longitude()"),
    },
    rule(
        &["ip", "ipv4", "ip_address"],
        &["ip_address"],
        "faker.internet.ipv4()",
    ),
    rule(&["ipv6"], &["ipv6_address"], "faker.internet.ipv6()"),
    rule(
        &["mac", "mac_address"],
        &["mac_address"],
        "faker.internet.mac()",
    ),
    rule(
        &["address", "street_address"],
        &[
            "street_address",
            "home_address",
            "billing_address",
            "shipping_address",
            "mailing_address",
            "postal_address",
        ],
        "faker.location.streetAddress()",
    ),
    rule(
        &["description", "notes", "message", "comment", "summary"],
        &["description", "notes", "message"],
        "faker.lorem.sentence()",
    ),
    rule(&["slug"], &["slug"], "faker.lorem.slug()"),
    rule(&["password"], &["password"], "faker.internet.password()"),
    rule(
        &["color", "colour"],
        &["color", "colour"],
        "faker.color.rgb()",
    ),
];

fn lookup(prop: &str) -> Option<&'static NameRule> {
    let name = prop.to_snake_case();
    NAME_RULES
        .iter()
        .find(|rule| rule.names.contains(&name.as_str()))
        .or_else(|| {
            NAME_RULES.iter().find(|rule| {
                rule.suffixes.iter().any(|suffix| {
                    name.strip_suffix(suffix)
                        .is_some_and(|rest| rest.is_empty() || rest.ends_with('_'))
                })
            })
        })
}

pub fn string_expr(prop: &str) -> Option<&'static str> {
    lookup(prop).map(|rule| rule.string)
}

pub fn number_expr(prop: &str) -> Option<&'static str> {
    lookup(prop).and_then(|rule| rule.number)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaginationField {
    Count,
    Page,
    Pages,
    PageSize,
    Offset,
    Next,
    Previous,
}

pub static PAGINATION_FIELDS: &[(PaginationField, &[&str])] = &[
    (
        PaginationField::Count,
        &[
            "count",
            "total",
            "total_count",
            "total_items",
            "total_results",
        ],
    ),
    (
        PaginationField::Page,
        &["page", "page_number", "current_page"],
    ),
    (
        PaginationField::Pages,
        &["pages", "total_pages", "page_count"],
    ),
    (
        PaginationField::PageSize,
        &["page_size", "per_page", "limit"],
    ),
    (PaginationField::Offset, &["offset"]),
    (
        PaginationField::Next,
        &["next", "next_cursor", "next_page_token", "next_url"],
    ),
    (
        PaginationField::Previous,
        &["previous", "prev", "previous_cursor", "previous_url"],
    ),
];

pub fn pagination_field(prop: &str) -> Option<PaginationField> {
    let name = prop.to_snake_case();
    PAGINATION_FIELDS
        .iter()
        .find(|(_, names)| names.contains(&name.as_str()))
        .map(|(field, _)| *field)
}
