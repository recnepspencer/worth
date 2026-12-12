use super::{quote, FieldKind, Group, JsonField, Operation, Post, Scalar};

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
    if !matches!(name, "bool" | "int" | "str" | "Omitted")
        && !name.starts_with("nested_")
        && !name.starts_with("key_")
        && !name.contains("__")
        && !name.ends_with('_')
        && !keyword(name)
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return name.to_owned();
    }
    let mut out = String::from("key_");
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
        Scalar::I8 => ("int", "integer", ", False, 8"),
        Scalar::I16 => ("int", "integer", ", False, 16"),
        Scalar::U8 => ("int", "integer", ", True, 8"),
        Scalar::U16 => ("int", "integer", ", True, 16"),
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
        types.push_str(
            "from dataclasses import dataclass, field as _field\nfrom .. import runtime as _wire\n",
        );
    }
    let mut fields = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let (ty, decoder, bounds) = scalar(kind);
        keys.push_str(&format!("{key},"));
        fields.push_str(&format!(
            "    {}: {ty} | None = _field()\n",
            attribute(name)
        ));
        values.push_str(&format!(
            "        None if f[{key}] is None else _wire.{decoder}(f[{key}]{bounds}),\n"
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
    row = _wire.record(value, ("id", "fields"))
    f = _wire.record(row["fields"], ({keys}))
    return {slug}_row(_wire.text(row["id"]), {slug}_fields(
{values}    ))
"#
    ));
    exports.push_str(&format!(
        "from .routes.{slug} import {slug}, {slug}_path\nfrom .types.{entity} import {slug}_row\n"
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

fn record(name: &str, fields: &[JsonField], input: bool, exports: &mut String) -> String {
    let mut nested = String::new();
    let mut members = String::new();
    let mut values = String::new();
    let mut keys = String::new();
    for field in fields {
        let key = quote(field.name);
        let attr = attribute(field.name);
        let source = if input {
            format!("value.{attr}")
        } else {
            format!("fields[{key}]")
        };
        let (mut ty, mut decode) = match &field.kind {
            FieldKind::Scalar(kind) => {
                let (ty, decoder, bounds) = scalar(*kind);
                (ty.to_owned(), format!("_wire.{decoder}({source}{bounds})"))
            }
            FieldKind::Record(children) => {
                let child = format!("nested_{name}__{attr}");
                exports.push_str(&format!(", {child}"));
                nested.push_str(&record(&child, children, input, exports));
                (child.clone(), format!("_{child}({source})"))
            }
        };
        if field.nullable {
            ty.push_str(" | None");
            decode = format!("None if {source} is None else {decode}");
        }
        if input {
            let line = format!("data[{key}] = {decode}\n");
            if field.optional() {
                ty.push_str(" | _wire.Omitted = _field(default=_wire.Omitted.FIELD)");
                values.push_str(&format!(
                    "    if {source} is not _wire.Omitted.FIELD:\n        {line}"
                ));
            } else {
                values.push_str(&format!("    {line}"));
            }
        } else {
            keys.push_str(&format!("{key},"));
            values.push_str(&format!("        {decode},\n"));
        }
        // Explicit fields prevent inherited class attributes (e.g. type.mro)
        // from becoming implicit defaults before a required field.
        if !input || !field.optional() {
            ty.push_str(" = _field()");
        }
        members.push_str(&format!("    {attr}: {ty}\n"));
    }
    if fields.is_empty() {
        members.push_str("    pass\n");
    }
    let function = if input {
        format!("def _{name}(value: object) -> dict[str, object]:\n    if not isinstance(value, {name}):\n        raise ValueError\n    data: dict[str, object] = {{}}\n{values}    return data")
    } else {
        let bind = if fields.is_empty() { "" } else { "fields = " };
        format!("def _{name}(value: object) -> {name}:\n    {bind}_wire.record(value, ({keys}))\n    return {name}(\n{values}    )")
    };
    let kw = if input { ", kw_only=True" } else { "" };
    format!(
        "{nested}@dataclass(frozen=True, slots=True{kw})\nclass {name}:\n{members}\n\n{function}\n\n\n"
    )
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    exports.push_str(&format!(
        "from .routes.{slug} import {slug}, {slug}_path, {slug}_input, {slug}_output"
    ));
    let field_import = if route.shape.input.is_empty() && route.shape.output.is_empty() {
        ""
    } else {
        ", field as _field"
    };
    let input = record(&format!("{slug}_input"), &route.shape.input, true, exports);
    let output = record(
        &format!("{slug}_output"),
        &route.shape.output,
        false,
        exports,
    );
    exports.push('\n');
    let (option, tag) = if route.shape.conditional {
        (", if_match: str | None = None", "if_match")
    } else {
        ("", "None")
    };
    format!(
        r#"from __future__ import annotations
from dataclasses import dataclass{field_import}
from .. import runtime as _wire

{slug}_path = {path}


{input}{output}def {slug}(request: _wire.ActionAdapter, value: {slug}_input, *, idempotency_key: str | None = None{option}) -> _wire.ActionResult[{slug}_output]:
    try:
        data = _{slug}_input(value)
    except ValueError:
        return _wire.Decode()
    return _wire.post(request, {slug}_path, data, _{slug}_output, idempotency_key, {tag})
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
    let mut merged = String::new();
    let mut keys = String::new();
    let mut values = String::new();
    for &(name, kind) in &projection.fields {
        let attr = attribute(name);
        merged.push_str(&format!(
            "        row.fields.{attr} if isinstance(patch.{attr}, _wire.Omitted) else patch.{attr},\n"
        ));
        let key = quote(name);
        let (ty, decoder, bounds) = scalar(kind);
        keys.push_str(&format!("{key},"));
        fields.push_str(&format!(
            "    {}: {ty} | None | _wire.Omitted = _field()\n",
            attribute(name)
        ));
        values.push_str(&format!("        _wire.Omitted.FIELD if {key} not in f else None if f[{key}] is None else _wire.{decoder}(f[{key}]{bounds}),\n"));
    }
    if fields.is_empty() {
        fields.push_str("    pass\n");
    }
    format!(
        r#"from dataclasses import dataclass, field as _field
from ..live import page_route
from .. import runtime as _wire
from ..types.{entity} import decode_{slug}, {slug}_row, {slug}_fields
from .{slug} import {slug}_path


@dataclass(frozen=True, slots=True)
class Patch:
{fields}

def _patch(f: object) -> Patch:
    if not _wire.is_record(f) or not f or not f.keys() <= set(({keys})):
        raise ValueError
    return Patch(
{values}    )


def _update(row: {slug}_row, patch: Patch) -> {slug}_row:
    return {slug}_row(row.id, {slug}_fields(
{merged}    ))


{live} = page_route({slug}_path, decode_{slug}, _patch, lambda row: row.id, _update)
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
