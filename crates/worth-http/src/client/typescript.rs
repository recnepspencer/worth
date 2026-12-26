use super::{quote, Group, Operation, Post, Scalar};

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

export function {slug}(request: RequestAdapter, cursor?: string, limit?: number): Promise<ClientResult<{row}[]>> {{
  return get(request, {slug}_path, is_{row}, cursor, limit);
}}
"#
    )
}

fn record(name: &str, fields: &[(&str, Scalar)]) -> String {
    let mut members = String::new();
    let mut guard = String::new();
    for &(field, kind) in fields {
        let key = quote(field);
        let ty = scalar(kind);
        members.push_str(&format!("  {key}: {ty};\n"));
        let check = if ty == "number" {
            format!("integer(value[{key}], {})", kind == Scalar::U32)
        } else {
            format!("typeof value[{key}] === '{ty}'")
        };
        guard.push_str(&format!(
            " &&\n    Object.prototype.hasOwnProperty.call(value, {key}) && {check}"
        ));
    }
    let count = fields.len();
    format!(
        r#"
export interface {name} {{
{members}}}

function is_{name}(value: unknown): value is {name} {{
  return record(value) && Object.keys(value).length === {count}{guard};
}}
"#
    )
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let input = record(&format!("{slug}_input"), &route.shape.input);
    let output = record(&format!("{slug}_output"), &route.shape.output);
    let integer = if route
        .shape
        .input
        .iter()
        .chain(&route.shape.output)
        .any(|(_, kind)| scalar(*kind) == "number")
    {
        "integer, "
    } else {
        ""
    };
    format!(
        r#"import {{ {integer}post, record, type ActionAdapter, type ActionOptions, type ActionResult }} from '../runtime';
export const {slug}_path = {path};
{input}{output}
export async function {slug}(request: ActionAdapter, input: {slug}_input,
    options: ActionOptions = {{}}): Promise<ActionResult<{slug}_output>> {{
  if (!is_{slug}_input(input)) return {{ok: false, error: 'decode'}};
  return post(request, {slug}_path, input, is_{slug}_output, options);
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
