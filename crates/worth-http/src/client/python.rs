use super::{quote, Operation, Scalar};

fn keyword(name: &str) -> bool {
    matches!(
        name,
        "False"
            | "None"
            | "True"
            | "and"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "del"
            | "elif"
            | "else"
            | "except"
            | "finally"
            | "for"
            | "from"
            | "global"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "nonlocal"
            | "not"
            | "or"
            | "pass"
            | "raise"
            | "return"
            | "try"
            | "while"
            | "with"
            | "yield"
    )
}
pub(super) fn module_name(name: String) -> String {
    if keyword(&name) || name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    }
}

// Reserve the escape prefix as well, so a literal name cannot shadow an escaped name.
fn attribute(name: &str) -> String {
    if !keyword(name)
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return name.to_owned();
    }
    let mut out = String::from("_key_");
    for byte in name.bytes() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub(super) fn emit(route: &Operation<'_>, types: &mut String, exports: &mut String) -> String {
    let Operation {
        slug,
        entity,
        path,
        projection,
    } = route;
    if types.is_empty() {
        types.push_str("from dataclasses import dataclass\nfrom ..runtime import boolean, integer, record, text\n");
    }
    let mut fields = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let (ty, decoder) = match kind {
            Scalar::Bool => ("bool", "boolean"),
            Scalar::Text | Scalar::Decimal | Scalar::Entity => ("str", "text"),
            Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp => ("int", "integer"),
        };
        let unsigned = if kind == Scalar::Unsigned {
            ", True"
        } else {
            ""
        };
        keys.push_str(&format!("{key},"));
        fields.push_str(&format!("    {}: {ty} | None\n", attribute(name)));
        values.push_str(&format!(
            "        None if f[{key}] is None else {decoder}(f[{key}]{unsigned}),\n"
        ));
    }
    if fields.is_empty() {
        fields.push_str("    pass\n");
    }
    types.push_str(&format!(
        r#"

@dataclass(frozen=True, slots=True)
class {slug}_fields:
{fields}

@dataclass(frozen=True, slots=True)
class {slug}_row:
    id: str
    fields: {slug}_fields


def decode_{slug}(value: object) -> {slug}_row:
    row = record(value, ("id", "fields"))
    f = record(row["fields"], ({keys}))
    return {slug}_row(text(row["id"]), {slug}_fields(
{values}    ))
"#
    ));
    exports.push_str(&format!(
        "from .routes.{slug} import {slug}, {slug}_path, {slug}_row\n"
    ));
    let path = quote(path);
    format!(
        r#"from ..runtime import ClientResult, RequestAdapter, get
from ..types.{entity} import decode_{slug}, {slug}_row

{slug}_path = {path}


def {slug}(request: RequestAdapter) -> ClientResult[list[{slug}_row]]:
    return get(request, {slug}_path, decode_{slug})
"#
    )
}
