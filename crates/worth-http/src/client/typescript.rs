use super::{quote, Operation, Scalar};

pub(super) fn emit(route: &Operation<'_>, types: &mut String, exports: &mut String) -> String {
    let Operation {
        slug,
        entity,
        path,
        projection,
    } = route;
    let row = format!("{slug}_row");
    if types.is_empty() {
        types.push_str("import { record } from '../runtime';\n");
    }
    let mut fields = String::new();
    let mut guard = String::new();
    for &(name, kind) in &projection.fields {
        let key = quote(name);
        let ty = match kind {
            Scalar::Bool => "boolean",
            Scalar::Text | Scalar::Decimal | Scalar::Entity => "string",
            Scalar::Signed | Scalar::Unsigned | Scalar::Timestamp => "number",
        };
        fields.push_str(&format!("    {key}: {ty} | null;\n"));
        guard.push_str(&format!(" &&\n    Object.prototype.hasOwnProperty.call(f, {key}) && (f[{key}] === null || typeof f[{key}] === '{ty}')"));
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
  const f = v.fields;
  return record(f) && Object.keys(f).length === {count}{guard};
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
