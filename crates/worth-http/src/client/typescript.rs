use super::{quote, FieldKind, Group, JsonField, Operation, Post, Scalar};

fn scalar(kind: Scalar) -> &'static str {
    match kind {
        Scalar::Bool => "boolean",
        Scalar::Text | Scalar::Decimal | Scalar::Entity => "string",
        Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp => "bigint",
        Scalar::I8 | Scalar::I16 | Scalar::I32 | Scalar::U8 | Scalar::U16 | Scalar::U32 => "number",
    }
}

fn scalar_guard(kind: Scalar, value: &str) -> String {
    match kind {
        Scalar::Bool | Scalar::Text | Scalar::Decimal | Scalar::Entity => {
            format!("typeof {value} === '{}'", scalar(kind))
        }
        Scalar::Signed | Scalar::Timestamp => format!("wire.wideInteger({value})"),
        Scalar::Unsigned => format!("wire.wideInteger({value}, true)"),
        Scalar::I8 => format!("wire.integer({value}, false, 8)"),
        Scalar::I16 => format!("wire.integer({value}, false, 16)"),
        Scalar::U8 => format!("wire.integer({value}, true, 8)"),
        Scalar::U16 => format!("wire.integer({value}, true, 16)"),
        Scalar::I32 => format!("wire.integer({value}, false)"),
        Scalar::U32 => format!("wire.integer({value}, true)"),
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
    let row = format!("{slug}_row");
    if types.is_empty() {
        types.push_str("import * as wire from '../runtime';\n");
    }
    let mut fields = String::new();
    let mut cases = String::new();
    let mut wide = Vec::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let ty = scalar(kind);
        fields.push_str(&format!("    {key}: {ty} | null;\n"));
        let check = scalar_guard(kind, "value");
        if kind.wide() {
            wide.push(key.clone());
        }
        cases.push_str(&format!(
            "\n      case {key}: return value === null || {check};"
        ));
    }
    let wide = wide.join(", ");
    let count = projection.fields.len();
    types.push_str(&format!(
        r#"
export const {slug}_wide = [{wide}];
export interface {row} {{
  id: string;
  fields: {{
{fields}  }};
}}

export function is_{row}(v: unknown): v is {row} {{
  if (!wire.record(v) || Object.keys(v).length !== 2 || typeof v.id !== 'string') return false;
  return is_{slug}_patch(v.fields) && Object.keys(v.fields).length === {count};
}}

export function is_{slug}_patch(f: unknown): f is Partial<{row}['fields']> {{
  return wire.record(f) && Object.entries(f).every(([key, value]) => {{
    switch (key) {{{cases}
      default: return false;
    }}
  }});
}}
"#
    ));
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let path = quote(path);
    format!(
        r#"import {{ get, type ClientResult, type RequestAdapter }} from '../runtime';
import {{ is_{row}, {slug}_wide, type {row} }} from '../types/{entity}';
export type {{ {row} }};
export const {slug}_path = {path};

export function {slug}(request: RequestAdapter): Promise<ClientResult<{row}[]>> {{
  return get(request, {slug}_path, is_{row}, {slug}_wide);
}}
"#
    )
}

fn record(name: &str, fields: &[JsonField], input: bool) -> String {
    let mut nested = String::new();
    let mut members = String::new();
    let mut guard = String::new();
    let mut keys = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let key = quote(field.name);
        let (mut ty, mut check) = match &field.kind {
            FieldKind::Scalar(kind) => (
                scalar(*kind).to_owned(),
                scalar_guard(*kind, &format!("value[{key}]")),
            ),
            FieldKind::Record(children) => {
                let child = format!("{name}_{index}");
                nested.push_str(&record(&child, children, input));
                (child.clone(), format!("is_{child}(value[{key}])"))
            }
        };
        if field.nullable {
            ty.push_str(" | null");
            check = format!("(value[{key}] === null || {check})");
        }
        let has = format!("Object.prototype.hasOwnProperty.call(value, {key})");
        let optional = if input && field.optional() {
            ty.push_str(" | undefined");
            guard.push_str(&format!(
                " &&\n    (!{has} || value[{key}] === undefined || {check})"
            ));
            "?"
        } else {
            guard.push_str(&format!(" &&\n    {has} && {check}"));
            ""
        };
        members.push_str(&format!("  {key}{optional}: {ty};\n"));
        keys.push(key);
    }
    let allowed = if keys.is_empty() {
        // An empty interface also accepts primitives and nonempty objects.
        members.push_str("  [key: string]: never;\n");
        "Object.keys(value).length === 0".to_owned()
    } else {
        format!(
            "Object.keys(value).every(k => [{}].includes(k))",
            keys.join(", ")
        )
    };
    let export = if name.ends_with("_input") || name.ends_with("_output") {
        "export "
    } else {
        ""
    };
    format!(
        r#"{nested}
{export}interface {name} {{
{members}}}

function is_{name}(value: unknown): value is {name} {{
  return wire.record(value) && {allowed}{guard};
}}
"#
    )
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let input = record(&format!("{slug}_input"), &route.shape.input, true);
    let output = record(&format!("{slug}_output"), &route.shape.output, false);
    let (options, conditional) = if route.shape.conditional {
        ("ConditionalOptions", "true")
    } else {
        ("ActionOptions", "false")
    };
    format!(
        r#"import * as wire from '../runtime';
export const {slug}_path = {path};
{input}{output}
export async function {slug}(request: wire.ActionAdapter, input: {slug}_input,
    options: wire.{options} = {{}}): Promise<wire.ActionResult<{slug}_output>> {{
  if (!is_{slug}_input(input)) return {{ok: false, kind: 'decode'}};
  return wire.post(request, {slug}_path, input, is_{slug}_output, options, {conditional});
}}
"#
    )
}

pub(super) fn subscription(route: &Operation<'_>) -> String {
    let Operation {
        live, slug, entity, ..
    } = route;
    format!(
        r#"import {{ pageRoute }} from '../live';
import {{ is_{slug}_row, is_{slug}_patch, {slug}_wide }} from '../types/{entity}';
import {{ {slug}_path }} from './{slug}';
export const {live} = pageRoute({slug}_path, is_{slug}_row, is_{slug}_patch, {slug}_wide);
"#
    )
}

pub(super) fn group(route: &Group) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    let ty = scalar(route.key);
    let check = scalar_guard(route.key, "key");
    let wide = route.key.wide();
    let import = if matches!(ty, "number" | "bigint") {
        "import * as wire from '../runtime';\n"
    } else {
        ""
    };
    format!(
        r#"import {{ groupRoute }} from '../live';
{import}export const {slug} = groupRoute({path}, (key): key is {ty} => {check}, {wide});
"#
    )
}
