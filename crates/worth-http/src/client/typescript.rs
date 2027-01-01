use super::{quote, Group, Operation, Post, Scalar};

fn scalar(kind: Scalar) -> &'static str {
    match kind {
        Scalar::Bool => "boolean",
        Scalar::Text | Scalar::Decimal | Scalar::Entity => "string",
        Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp => "bigint",
        Scalar::I8 | Scalar::U8 | Scalar::I16 | Scalar::U16 | Scalar::I32 | Scalar::U32 => "number",
    }
}

fn wide(fields: &[(&str, Scalar)]) -> String {
    let names = fields
        .iter()
        .filter(|(_, kind)| scalar(*kind) == "bigint")
        .map(|(name, _)| quote(name))
        .collect::<Vec<_>>();
    format!("[{}]", names.join(", "))
}

fn members(fields: &[(&str, Scalar)], optional: &[&str], nullable: &[&str]) -> String {
    let mut result = String::new();
    for &(name, kind) in fields {
        let (mark, null) = if optional.contains(&name) {
            ("?", " | null")
        } else if nullable.contains(&name) {
            ("", " | null")
        } else {
            ("", "")
        };
        result.push_str(&format!(
            "  {}{mark}: {}{null};\n",
            quote(name),
            scalar(kind)
        ));
    }
    result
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
        types.push_str("import * as runtime from '../runtime';\n");
    }
    let mut fields = String::new();
    let mut guard = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let ty = scalar(kind);
        let valid = check(kind, "value", "runtime.");
        fields.push_str(&format!("    {key}: {ty} | null;\n"));
        guard.push_str(&format!(
            "\n      case {key}: return value === null || {valid};"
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
  if (!runtime.record(v) || Object.keys(v).length !== 2 || typeof v.id !== 'string') return false;
  return is_{slug}_patch(v.fields) && Object.keys(v.fields).length === {count};
}}

export function is_{slug}_patch(f: unknown): f is Partial<{row}['fields']> {{
  return runtime.record(f) && Object.entries(f).every(([key, value]) => {{
    switch (key) {{{guard}
      default: return false;
    }}
  }});
}}
"#
    ));
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let path = quote(path);
    let wide = wide(&projection.fields);
    let (params, arg, values) = if projection.params.is_empty() {
        (String::new(), String::new(), "{}")
    } else {
        (
            format!(
                "export interface {slug}_params {{\n{}}}\n",
                members(
                    &projection.params,
                    &[],
                    &super::body_fields(route.path, &projection.nullable)
                )
            ),
            format!("params: {slug}_params, "),
            "params",
        )
    };
    format!(
        r#"import {{ get, type ClientResult, type RequestAdapter }} from '../runtime';
import {{ is_{row}, type {row} }} from '../types/{entity}';
export type {{ {row} }};
export const {slug}_path = {path};

{params}export function {slug}(request: RequestAdapter, {arg}cursor?: string, limit?: number): Promise<ClientResult<{row}[]>> {{
  return get(request, {slug}_path, is_{row}, cursor, limit, {values}, {wide});
}}
"#
    )
}

fn check(kind: Scalar, value: &str, prefix: &str) -> String {
    if let Some((min, max)) = kind.bounds() {
        return format!("{prefix}integer({value}, {min}, {max})");
    }
    match scalar(kind) {
        "bigint" => format!("{prefix}wideInteger({value}, {})", kind == Scalar::Unsigned),
        ty => format!("typeof {value} === '{ty}'"),
    }
}
fn record(name: &str, fields: &[(&str, Scalar)], optional: &[&str], nullable: &[&str]) -> String {
    let members = members(fields, optional, nullable);
    let mut guard = String::new();
    let mut keys = Vec::new();
    for &(field, kind) in fields {
        let key = quote(field);
        let valid = check(kind, &format!("value[{key}]"), "");
        let own = format!("Object.prototype.hasOwnProperty.call(value, {key})");
        guard.push_str(&if optional.contains(&field) {
            format!(" &&\n    (!{own} || value[{key}] === null || {valid})")
        } else if nullable.contains(&field) {
            format!(" &&\n    {own} && (value[{key}] === null || {valid})")
        } else {
            format!(" &&\n    {own} && {valid}")
        });
        keys.push(key);
    }
    let keys = keys.join(", ");
    let exact = if optional.is_empty() {
        format!("Object.keys(value).length === {}", fields.len())
    } else {
        format!("Object.keys(value).every(key => [{keys}].includes(key))")
    };
    format!(
        r#"
export interface {name} {{
{members}}}

function is_{name}(value: unknown): value is {name} {{
  return record(value) && {exact}{guard};
}}
"#
    )
}

pub(super) fn action(route: &Post<'_>, exports: &mut String) -> String {
    let slug = &route.slug;
    let path = quote(route.path);
    let shape = route.shape;
    exports.push_str(&format!("export * from './routes/{slug}';\n"));
    let input = record(
        &format!("{slug}_input"),
        &shape.input,
        &super::body_fields(route.path, &shape.optional),
        &[],
    );
    let output = if shape.output.is_empty() {
        let (ty, guard) = shape.scalar.map_or_else(
            || ("null", "value === null".to_owned()),
            |kind| (scalar(kind), check(kind, "value", "")),
        );
        format!("export type {slug}_output = {ty};\nfunction is_{slug}_output(value: unknown): value is {slug}_output {{ return {guard}; }}\n")
    } else {
        record(
            &format!("{slug}_output"),
            &shape.output,
            &[],
            &shape.nullable,
        )
    };
    let mut imports = String::new();
    for (ty, name) in [("bigint", "wideInteger"), ("number", "integer")] {
        if shape
            .input
            .iter()
            .chain(&shape.output)
            .chain(&shape.review)
            .any(|(_, kind)| scalar(*kind) == ty)
            || shape.scalar.is_some_and(|k| scalar(k) == ty)
        {
            imports.push_str(&format!("{name}, "));
        }
    }
    let options = if shape.reviewed {
        "ActionOptions & {ifMatch: string}"
    } else {
        "ActionOptions = {}"
    };
    let wide_output = wide(&shape.output);
    let scalar_output = shape.scalar.is_some_and(|kind| scalar(kind) == "bigint");
    let (mut helpers, mut suffix, mut digest, mut argument) = (String::new(), "", "", "");
    if shape.quorum {
        imports.push_str("plan, approve, type Vote, ");
        let wide_review = wide(&shape.review);
        let review = record(
            &format!("{slug}_review"),
            &shape.review,
            &[],
            &shape.review_nullable,
        );
        helpers = format!(
            r#"
{review}
export function {slug}_plan(request: ActionAdapter, input: {slug}_input) {{
  return plan(request, {slug}_path, input, is_{slug}_input, is_{slug}_review, {wide_review});
}}
export async function {slug}_approve(request: ActionAdapter, input: {slug}_input, digest: string): Promise<Vote> {{
  if (!is_{slug}_input(input)) return {{ok: false, error: 'decode'}};
  return approve(request, {slug}_path, input, digest);
}}
"#
        );
        suffix = "_execute";
        digest = " digest: string,";
        argument = ", digest";
    }
    format!(
        r#"import {{ {imports}post, record, type ActionAdapter, type ActionOptions, type ActionResult }} from '../runtime';
export const {slug}_path = {path};
{input}{output}{helpers}
export async function {slug}{suffix}(request: ActionAdapter, input: {slug}_input,{digest}
    options: {options}): Promise<ActionResult<{slug}_output>> {{
  if (!is_{slug}_input(input)) return {{ok: false, error: 'decode'}};
  return post(request, {slug}_path, input, is_{slug}_output, options, {wide_output}, {scalar_output}{argument});
}}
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
    let wide = wide(&projection.fields);
    let (import, func, arg) = if projection.params.is_empty() {
        (String::new(), String::new(), "{}")
    } else {
        (
            format!(", type {slug}_params"),
            format!("(params: {slug}_params) => "),
            "params",
        )
    };
    format!(
        r#"import {{ pageRoute }} from '../live';
import {{ is_{slug}_row, is_{slug}_patch }} from '../types/{entity}';
import {{ {slug}_path{import} }} from './{slug}';
export const {live} = {func}pageRoute({slug}_path, is_{slug}_row, is_{slug}_patch, {arg}, {wide});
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
