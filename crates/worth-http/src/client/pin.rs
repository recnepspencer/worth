//! Match the exact response records decoded by generated clients.
//! Action inputs alone may gain optional fields.
use super::{ClientContract, Scalar};
use crate::Error;
use serde_json::{json, Map, Value};

fn record(fields: &[(&str, Scalar)], optional: &[&str]) -> Value {
    Value::Object(
        fields
            .iter()
            .map(|(key, ty)| {
                let suffix = if optional.contains(key) { "?" } else { "" };
                (key.to_string(), Value::String(format!("{ty:?}{suffix}")))
            })
            .collect(),
    )
}

impl ClientContract<'_> {
    fn wire(&self) -> Value {
        let mut paths = Map::new();
        for route in &self.routes {
            let page = route.projection;
            paths.insert(
                format!("GET {}", route.path),
                json!({
                    "params":record(&page.params,&super::body_fields(route.path,&page.nullable)),"fields":record(&page.fields,&[]),
                    "live":["sse","ws"]
                }),
            );
        }
        for route in &self.actions {
            let shape = route.shape;
            let output = match shape.scalar {
                Some(kind) => json!(format!("{kind:?}")),
                None if shape.output.is_empty() => Value::Null,
                None => record(&shape.output, &shape.nullable),
            };
            paths.insert(
                format!("POST {}", route.path),
                json!({
                    "input":record(&shape.input,&super::body_fields(route.path,&shape.optional)),"output":output,
                    "reviewed":shape.reviewed,"fresh_auth":shape.fresh,"quorum":shape.quorum, "review":record(&shape.review,&shape.review_nullable)
                }),
            );
        }
        for route in &self.groups {
            paths.insert(
                format!("WS {}", route.path),
                json!({"key":format!("{:?}",route.key)}),
            );
        }
        for route in &self.media {
            paths.insert(
                format!("MEDIA {}", route.path),
                json!({"field":route.field}),
            );
        }
        Value::Object(paths)
    }

    pub fn wire_contract(&self) -> String {
        self.wire().to_string() + "\n"
    }
    pub fn openapi(&self) -> String {
        super::openapi::document(self)
    }

    pub fn check_pin(&self, pin: &str) -> Result<(), Error> {
        let old: Value = serde_json::from_str(pin)
            .map_err(|e| Error::Contract(format!("invalid wire contract: {e}")))?;
        compare("contract", &old, &self.wire())
    }
}

fn compare(path: &str, old: &Value, new: &Value) -> Result<(), Error> {
    if let (Value::Object(before), Value::Object(after)) = (old, new) {
        for (key, value) in before {
            if let Some(current) = after.get(key) {
                compare(&format!("{path}.{key}"), value, current)?;
            } else {
                let candidates = after
                    .iter()
                    .filter(|(name, ty)| !before.contains_key(*name) && *ty == value)
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>();
                let fix = if matches!(
                    path.rsplit('.').next(),
                    Some("fields" | "input" | "output" | "params")
                ) {
                    let target = if let [name] = candidates.as_slice() {
                        format!(" on `{name}`")
                    } else {
                        String::new()
                    };
                    format!("restore the field or add #[worth(wire = {key:?})]{target}")
                } else {
                    "restore the pinned operation".into()
                };
                return Err(Error::Contract(format!(
                    "{path}.{key} was removed or renamed; {fix}"
                )));
            }
        }
        if (path.ends_with(".fields") || path.ends_with(".output") || path.ends_with(".params"))
            && let Some(key) = after.keys().find(|key| !before.contains_key(*key))
        {
            return Err(Error::Contract(format!(
                "{path}.{key} was added to an exact record; version the route"
            )));
        }
        if path.ends_with(".input") {
            for (key, value) in after {
                if !before.contains_key(key) && !value.as_str().is_some_and(|ty| ty.ends_with('?'))
                {
                    return Err(Error::Contract(format!("{path}.{key} is a new required input; make it optional or version the route")));
                }
            }
        }
        Ok(())
    } else if old == new {
        Ok(())
    } else {
        Err(Error::Contract(format!(
            "{path} changed from {old} to {new}; restore its wire type or version the route"
        )))
    }
}
