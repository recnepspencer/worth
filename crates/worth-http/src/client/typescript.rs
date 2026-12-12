use super::{quote, FieldKind, Group, JsonField, Operation, Post, Scalar};

fn scalar(kind: Scalar) -> &'static str {
    match kind {
        Scalar::Bool => "boolean",
        Scalar::Text | Scalar::Decimal | Scalar::Entity => "string",
        Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp | Scalar::I32 | Scalar::U32 => {
            "number"
        }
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
        types.push_str("import { record } from '../runtime';\n");
    }
    let mut fields = String::new();
    let mut guard = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let ty = scalar(kind);
        fields.push_str(&format!("    {key}: {ty} | null;\n"));
        guard.push_str(&format!(
            "\n      case {key}: return value === null || typeof value === '{ty}';"
        ));
    }
    let count = projection.fields.len();
    types.push_str(&format!(
        r#"
export interface {row} {{
  id: string;
  fields: {{
{fields}  }};
}}

export function is_{row}(v: unknown): v is {row} {{
  if (!record(v) || Object.keys(v).length !== 2 || typeof v.id !== 'string') return false;
  return is_{slug}_patch(v.fields) && Object.keys(v.fields).length === {count};
}}

export function is_{slug}_patch(f: unknown): f is Partial<{row}['fields']> {{
  return record(f) && Object.entries(f).every(([key, value]) => {{
    switch (key) {{{guard}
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
import {{ is_{row}, type {row} }} from '../types/{entity}';
export type {{ {row} }};
export const {slug}_path = {path};

export function {slug}(request: RequestAdapter): Promise<ClientResult<{row}[]>> {{
  return get(request, {slug}_path, is_{row});
}}
"#
    )
}

fn record(name: &str, fields: &[JsonField], input: bool, integer: &mut bool) -> String {
    let mut nested = String::new();
    let mut members = String::new();
    let mut guard = String::new();
    let mut keys = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let key = quote(field.name);
        let (mut ty, mut check) = match &field.kind {
            FieldKind::Scalar(kind) => {
                let ty = scalar(*kind);
                let check = if ty == "number" {
                    *integer = true;
                    format!("integer(value[{key}], {})", *kind == Scalar::U32)
                } else {
                    format!("typeof value[{key}] === '{ty}'")
                };
                (ty.to_owned(), check)
            }
            FieldKind::Record(children) => {
                let child = format!("{name}_{index}");
                nested.push_str(&record(&child, children, input, integer));
                (child.clone(), format!("is_{child}(value[{key}])"))
            }
        };
        if field.nullable {
            ty.push_str(" | null");
            check = format!("(value[{key}] === null || {check})");
        }
        let has = format!("Object.prototype.hasOwnProperty.call(value, {key})");
        let optional = if input && field.optional() {
            guard.push_str(&format!(" &&\n    (!{has} || {check})"));
            "?"
        } else {
            guard.push_str(&format!(" &&\n    {has} && {check}"));
            ""
        };
        members.push_str(&format!("  {key}{optional}: {ty};\n"));
        keys.push(key);
    }
    let allowed = if keys.is_empty() {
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
  return record(value) && {allowed}{guard};
}}
"#
    )
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let mut numbers = false;
    let input = record(
        &format!("{slug}_input"),
        &route.shape.input,
        true,
        &mut numbers,
    );
    let output = record(
        &format!("{slug}_output"),
        &route.shape.output,
        false,
        &mut numbers,
    );
    let integer = if numbers { "integer, " } else { "" };
    let (options, conditional) = if route.shape.conditional {
        ("ConditionalOptions", "true")
    } else {
        ("ActionOptions", "false")
    };
    format!(
        r#"import {{ {integer}post, record, type ActionAdapter, type {options}, type ActionResult }} from '../runtime';
export const {slug}_path = {path};
{input}{output}
export async function {slug}(request: ActionAdapter, input: {slug}_input,
    options: {options} = {{}}): Promise<ActionResult<{slug}_output>> {{
  if (!is_{slug}_input(input)) return {{ok: false, error: 'decode'}};
  return post(request, {slug}_path, input, is_{slug}_output, options, {conditional});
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
import {{ is_{slug}_row, is_{slug}_patch }} from '../types/{entity}';
import {{ {slug}_path }} from './{slug}';
export const {live} = pageRoute({slug}_path, is_{slug}_row, is_{slug}_patch);
"#
    )
}

pub(super) fn group(route: &Group) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    let ty = scalar(route.key);
    format!(
        r#"import {{ groupRoute }} from '../live';
export const {slug} = groupRoute({path}, (key): key is {ty} => typeof key === '{ty}');
"#
    )
}
