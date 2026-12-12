use super::{Operation, Scalar};
use serde_json::{json, Map, Value};

fn schema(kind: Scalar) -> Value {
    match kind {
        Scalar::Bool => json!({"type":["boolean","null"]}),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => json!({"type":["string","null"]}),
        Scalar::Signed | Scalar::Timestamp => {
            json!({"type":["integer","null"],"minimum":i64::MIN,"maximum":i64::MAX})
        }
        Scalar::Unsigned => json!({"type":["integer","null"],"minimum":0,"maximum":u64::MAX}),
    }
}

pub(super) fn document(routes: &[Operation<'_>]) -> String {
    let mut paths = Map::new();
    for route in routes {
        let fields = route
            .projection
            .fields
            .iter()
            .map(|&(key, kind)| (key.to_owned(), schema(kind)))
            .collect::<Map<_, _>>();
        let required = fields.keys().collect::<Vec<_>>();
        let row = json!({"type":"object","additionalProperties":false,"required":["id","fields"],
            "properties":{"id":{"type":"string"},"fields":{"type":"object","additionalProperties":false,
                "properties":fields,"required":required}}});
        paths.insert(route.path.to_owned(),json!({"get":{"operationId":route.slug,"responses":{
            "200":{"description":"Disclosed page","headers":{"ETag":{"required":true,"schema":{"type":"string"}}},
                "content":{"application/json":{"schema":{"type":"array","items":row}}}},
            "default":{"description":"Request refused","content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/Problem"}}}}
        }}}));
    }
    let problem = json!({"type":"object","required":["type","title","status","code","kind","retryable","fix_hint"],
        "properties":{"type":{"type":"string"},"title":{"type":"string"},"status":{"type":"integer"},
            "code":{"type":"string"},"kind":{"type":"string"},"retryable":{"type":"boolean"},
            "fix_hint":{"type":"string"},"gate_reason":{"type":"string"}}});
    json!({"openapi":"3.1.0","info":{"title":"WORTH","version":"1"},"paths":paths,"components":{"schemas":{"Problem":problem}}}).to_string()+"\n"
}
