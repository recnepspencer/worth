use super::{quote, Group, Operation, Post, Scalar};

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

fn scalar(kind: Scalar) -> (&'static str, &'static str, &'static str) {
    match kind {
        Scalar::Bool => ("bool", "boolean", ""),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => ("str", "text", ""),
        Scalar::Signed | Scalar::Timestamp => ("int", "integer", ""),
        Scalar::Unsigned => ("int", "integer", ", True"),
        Scalar::I32 => ("int", "integer", ", False, 32"),
        Scalar::U32 => ("int", "integer", ", True, 32"),
    }
}

pub(super) fn emit(route: &Operation<'_>, types: &mut String, exports: &mut String) -> String {
    let Operation {
        slug,
        entity,
        path,
        projection,
        ..
    } = route;
    if types.is_empty() {
        types.push_str("from dataclasses import dataclass\nfrom ..runtime import boolean, integer, record, text\n");
    }
    let mut fields = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let (ty, decoder, bounds) = scalar(kind);
        keys.push_str(&format!("{key},"));
        fields.push_str(&format!("    {}: {ty} | None\n", attribute(name)));
        values.push_str(&format!(
            "        None if f[{key}] is None else {decoder}(f[{key}]{bounds}),\n"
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


def {slug}(request: RequestAdapter, *, cursor: str | None = None, limit: int | None = None) -> ClientResult[list[{slug}_row]]:
    return get(request, {slug}_path, decode_{slug}, cursor, limit)
"#
    )
}

fn record(name: &str, fields: &[(&str, Scalar)]) -> String {
    let mut body = format!("@dataclass(frozen=True, slots=True)\nclass {name}:\n");
    if fields.is_empty() {
        body.push_str("    pass\n");
    }
    for &(key, kind) in fields {
        body.push_str(&format!("    {}: {}\n", attribute(key), scalar(kind).0));
    }
    body
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    exports.push_str(&format!(
        "from .routes.{slug} import {slug}, {slug}_path, {slug}_input, {slug}_output\n"
    ));
    let input = record(&format!("{slug}_input"), &route.shape.input);
    let output = record(&format!("{slug}_output"), &route.shape.output);
    let mut data = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(field, kind) in &route.shape.input {
        let (_, decoder, bounds) = scalar(kind);
        data.push_str(&format!(
            "            {}: {decoder}(value.{}{bounds}),\n",
            quote(field),
            attribute(field)
        ));
    }
    for &(field, kind) in &route.shape.output {
        let (_, decoder, bounds) = scalar(kind);
        let key = quote(field);
        keys.push_str(&format!("{key},"));
        values.push_str(&format!("        {decoder}(fields[{key}]{bounds}),\n"));
    }
    format!(
        r#"from dataclasses import dataclass
from ..runtime import ActionAdapter, ActionResult, boolean, integer, post, record, text

{slug}_path = {path}


{input}

{output}

def _decode(value: object) -> {slug}_output:
    fields = record(value, ({keys}))
    return {slug}_output(
{values}    )


def {slug}(request: ActionAdapter, value: {slug}_input, *, idempotency_key: str | None = None,
           if_match: str | None = None) -> ActionResult[{slug}_output]:
    if not isinstance(value, {slug}_input):
        return ActionResult(error="decode")
    try:
        data: dict[str, object] = {{
{data}        }}
    except ValueError:
        return ActionResult(error="decode")
    return post(request, {slug}_path, data, _decode, idempotency_key, if_match)
"#
    )
}

pub(super) fn subscription(route: &Operation<'_>) -> String {
    let Operation {
        live,
        slug,
        entity,
        projection,
        ..
    } = route;
    let mut fields = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let (ty, decoder, bounds) = scalar(kind);
        keys.push_str(&format!("{key},"));
        fields.push_str(&format!("    {}: {ty} | None | Omitted\n", attribute(name)));
        values.push_str(&format!("        Omitted.FIELD if {key} not in f else None if f[{key}] is None else {decoder}(f[{key}]{bounds}),\n"));
    }
    if fields.is_empty() {
        fields.push_str("    pass\n");
    }
    format!(
        r#"from dataclasses import dataclass
from ..live import Omitted, page_route
from ..runtime import boolean, integer, text
from ..types.{entity} import decode_{slug}
from .{slug} import {slug}_path


@dataclass(frozen=True, slots=True)
class Patch:
{fields}

def _patch(f: object) -> Patch:
    if not isinstance(f, dict) or not f or not f.keys() <= set(({keys})):
        raise ValueError
    return Patch(
{values}    )


{live} = page_route({slug}_path, decode_{slug}, _patch)
"#
    )
}

pub(super) fn group(route: &Group) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    let (ty, decoder, bounds) = scalar(route.key);
    format!(
        r#"from ..live import group_route
from ..runtime import {decoder}


def _key(value: object) -> {ty}:
    return {decoder}(value{bounds})


{slug} = group_route({path}, _key)
"#
    )
}
