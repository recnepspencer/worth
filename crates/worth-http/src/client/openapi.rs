use super::{Operation, Post, Scalar};
use serde_json::{json, Map, Value};

fn schema(kind: Scalar) -> Value {
    match kind {
        Scalar::Bool => json!({"type":"boolean"}),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => json!({"type":"string"}),
        Scalar::I32 => json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX}),
        Scalar::U32 => json!({"type":"integer","minimum":0,"maximum":u32::MAX}),
        Scalar::Signed | Scalar::Timestamp => {
            json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX})
        }
        Scalar::Unsigned => json!({"type":"integer","minimum":0,"maximum":u64::MAX}),
    }
}

fn record(fields: &[(&str, Scalar)], nullable: bool) -> Value {
    let mut properties = Map::new();
    for &(name, kind) in fields {
        let mut field = schema(kind);
        if nullable && let Some(ty) = field.get_mut("type") {
            *ty = json!([ty.take(), "null"]);
        }
        properties.insert(name.to_owned(), field);
    }
    let required = properties.keys().collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"properties":properties,"required":required})
}

pub(super) fn document(routes: &[Operation<'_>], actions: &[Post<'_>]) -> String {
    let mut paths = Map::new();
    let refusal = json!({"description":"Request refused","content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/Problem"}}}});
    for route in routes {
        let row = json!({"type":"object","additionalProperties":false,"required":["id","fields"],
            "properties":{"id":{"type":"string"},"fields":record(&route.projection.fields,true)}});
        paths.insert(route.path.to_owned(),json!({"get":{"operationId":route.slug,"responses":{
            "200":{"description":"Disclosed page","headers":{"ETag":{"required":true,"schema":{"type":"string"}}},
                "content":{"application/json":{"schema":{"type":"array","items":row}}}},
            "default":refusal
        }}}));
    }
    for route in actions {
        let executed = json!({"type":"object","additionalProperties":false,"required":["outcome","result"],
            "properties":{"outcome":{"const":"Executed"},"result":record(&route.shape.output,false)}});
        let replayed = json!({"type":"object","additionalProperties":false,"required":["outcome","committed","route"],
            "properties":{"outcome":{"const":"Replayed"},"committed":{"const":true},"route":{"const":route.path}}});
        let operation = json!({"operationId":route.slug,"parameters":[
            {"name":"Idempotency-Key","in":"header","schema":{"type":"string","minLength":1,"maxLength":256}},
            {"name":"If-Match","in":"header","schema":{"type":"string"}}],
            "requestBody":{"required":true,"content":{"application/json":{"schema":record(&route.shape.input,false)}}},
            "responses":{"200":{"description":"Action outcome","content":{"application/json":{"schema":{"oneOf":[executed,replayed]}}}},
                "409":refusal,"412":refusal,"default":refusal}});
        if let Value::Object(item) = paths.entry(route.path).or_insert_with(|| json!({})) {
            item.insert("post".into(), operation);
        }
    }
    let problem = json!({"type":"object","required":["type","title","status","code","kind","retryable","fix_hint"],
        "properties":{"type":{"type":"string"},"title":{"type":"string"},"status":{"type":"integer"},
            "code":{"type":"string"},"kind":{"type":"string"},"retryable":{"type":"boolean"},
            "fix_hint":{"type":"string"},"gate_reason":{"type":"string"}}});
    json!({"openapi":"3.1.0","info":{"title":"WORTH","version":"1"},"paths":paths,"components":{"schemas":{"Problem":problem}}}).to_string()+"\n"
}
