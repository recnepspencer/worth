use super::{ClientContract, Media, Scalar};
use serde_json::{json, Map, Value};

/// A JSON string literal, which generated TypeScript accepts.
pub(super) fn quote(value: &str) -> String {
    Value::from(value).to_string()
}

fn schema(kind: Scalar) -> Value {
    match kind {
        Scalar::Bool => json!({"type":"boolean"}),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => json!({"type":"string"}),
        Scalar::I8 => json!({"type":"integer","minimum":i8::MIN,"maximum":i8::MAX}),
        Scalar::U8 => json!({"type":"integer","minimum":u8::MIN,"maximum":u8::MAX}),
        Scalar::I16 => json!({"type":"integer","minimum":i16::MIN,"maximum":i16::MAX}),
        Scalar::U16 => json!({"type":"integer","minimum":u16::MIN,"maximum":u16::MAX}),
        Scalar::I32 => json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX}),
        Scalar::U32 => json!({"type":"integer","minimum":0,"maximum":u32::MAX}),
        Scalar::Signed | Scalar::Timestamp => {
            json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX})
        }
        Scalar::Unsigned => json!({"type":"integer","minimum":0,"maximum":u64::MAX}),
    }
}

fn object(properties: Value) -> Value {
    let required = properties
        .as_object()
        .into_iter()
        .flat_map(Map::keys)
        .collect::<Vec<_>>();
    json!({"type":"object","additionalProperties":false,"properties":properties,"required":required})
}

fn properties(fields: &[(&str, Scalar)], nullable: impl Fn(&str) -> bool) -> Value {
    let mut properties = Map::new();
    for &(name, kind) in fields {
        let mut field = schema(kind);
        if nullable(name)
            && let Some(ty) = field.get_mut("type")
        {
            *ty = json!([ty.take(), "null"]);
        }
        properties.insert(name.to_owned(), field);
    }
    Value::Object(properties)
}

fn subscription(path: &str, item: &Value, change: Value, params: &Value) -> Value {
    let cursor = json!({"type":"string"});
    let actual = if path.contains('{') {
        json!({"type":"string"})
    } else {
        json!({"const":path})
    };
    let target = json!({"path":actual,"params":params});
    let mut resume = target.clone();
    if let Value::Object(fields) = &mut resume {
        fields.insert("cursor".into(), cursor.clone());
    }
    json!({
        "path":path,
        "send":{"oneOf":[object(json!({"Subscribe":object(target)})),object(json!({"Resume":object(resume)})),
            {"enum":["Unsubscribe","KeepAlive"]}]},
        "receive":{"oneOf":[
            object(json!({"Reset":object(json!({"page":{"type":"array","items":item},"cursor":cursor}))})),
            object(json!({"Delta":object(json!({"changes":{"type":"array","items":change},"cursor":cursor}))})),
            object(json!({"UpToDate":object(json!({"cursor":cursor}))})),
            object(json!({"Answer":{"$ref":"#/components/schemas/Problem"}})),
            {"enum":["Revoked","KeepAlive"]}
        ]}
    })
}

fn page(path: &str, row: &Value, fields: &Value, params: &Value) -> Value {
    let id = json!({"type":"string"});
    let patch =
        json!({"type":"object","minProperties":1,"additionalProperties":false,"properties":fields});
    let changes = json!({"oneOf":[
        object(json!({"Enter":object(json!({"at":schema(Scalar::Unsigned),"row":row}))})),
        object(json!({"Leave":object(json!({"id":id}))})),
        object(json!({"Update":object(json!({"id":id,"patch":patch}))}))
    ]});
    subscription(path, row, changes, params)
}

fn grouped(path: &str, key: Scalar) -> Value {
    let key = schema(key);
    let signed = schema(Scalar::Signed);
    let bound = json!({"anyOf":[signed,{"type":"null"}]});
    let bucket = object(
        json!({"key":key,"count":schema(Scalar::Unsigned),"sum":signed,"min":bound,"max":bound}),
    );
    let changes = json!({"oneOf":[object(json!({"Upsert":bucket})),
        object(json!({"Remove":object(json!({"key":key}))}))]});
    subscription(path, &bucket, changes, &json!({"type":"null"}))
}

fn media(route: &Media, refusal: &Value) -> Value {
    let header = |name: &str| json!({"in":"header","name":name,"schema":{"type":"string"}});
    let text = json!({"required":true,"schema":{"type":"string"}});
    let range = json!({"required":true,"schema":{"const":"bytes"}});
    let binary = json!({"type":"string","format":"binary"});
    let bytes = json!({"application/octet-stream":{"schema":binary}});
    let part = object(json!({(route.field):binary}));
    let download = json!({
        "operationId":format!("{}_download",route.slug),
        "description":"GET without a token reads the blob. Upload-Token alone probes the durable offset.",
        "parameters":[header("If-Match"),header("If-None-Match"),header("Range"),header("If-Range"),header("Upload-Token")],
        "responses":{
            "200":{"description":"Full blob","headers":{"ETag":text,"Accept-Ranges":range,"Content-Length":text},"content":bytes},
            "206":{"description":"Single byte range","headers":{"ETag":text,"Accept-Ranges":range,"Content-Range":text,"Content-Length":text},"content":bytes},
            "304":{"description":"Unchanged","headers":{"ETag":text,"Accept-Ranges":range}},
            "416":{"description":"Unsatisfiable range, empty body","headers":{"Content-Range":text,"Accept-Ranges":range}},
            "204":{"description":"Upload position","headers":{"Upload-Offset":text}},
            "404":refusal,"412":refusal,"default":refusal
        }
    });
    let upload = json!({
        "operationId":format!("{}_upload",route.slug),
        "description":"Send one named multipart file, or create with an empty body then append or finish raw bytes with token and decimal offset. No If-Match, If-None-Match, Range or Idempotency-Key.",
        "parameters":[{"in":"header","name":"Upload-Operation","schema":{"enum":["create","append","finish"]}},
            header("Upload-Token"),header("Upload-Offset")],
        "requestBody":{"content":{"multipart/form-data":{"schema":part},"application/octet-stream":{"schema":binary}}},
        "responses":{
            "201":{"description":"Created","headers":{"Upload-Token":text,"Upload-Offset":text}},
            "204":{"description":"Attached, or flushed with Upload-Offset for append",
                "headers":{"Upload-Offset":{"schema":{"type":"string"}}}},
            "404":refusal,"409":refusal,"413":refusal,"default":refusal
        }
    });
    json!({"get":download,"post":upload})
}

fn inputs(
    path: &str,
    fields: &[(&str, Scalar)],
    optional: &[&str],
    nullable: &[&str],
) -> (Vec<Value>, Value) {
    let mut params = Vec::new();
    let mut body = Map::new();
    let mut required = Vec::new();
    for &(name, kind) in fields {
        let mut ty = schema(kind);
        if path.contains(&format!("{{{name}}}")) {
            params.push(json!({"in":"path","name":name,"required":true,"schema":ty}));
        } else {
            if optional.contains(&name) {
                ty = json!({"anyOf":[ty,{"type":"null"}]});
            } else {
                if nullable.contains(&name) {
                    ty = json!({"anyOf":[ty,{"type":"null"}]});
                }
                required.push(name);
            }
            body.insert(name.to_owned(), ty);
        }
    }
    (
        params,
        json!({"type":"object","properties":body,"required":required,"additionalProperties":false}),
    )
}

fn post(paths: &mut Map<String, Value>, route: &super::Post<'_>, refusal: &Value) {
    let shape = route.shape;
    let (params, input) = inputs(route.path, &shape.input, &shape.optional, &[]);
    let output = match shape.scalar {
        Some(ty) => schema(ty),
        None if shape.output.is_empty() => json!({"type":"null"}),
        None => object(properties(&shape.output, |name| {
            shape.nullable.contains(&name)
        })),
    };
    let digest = json!({"type":"string"});
    let verbs: &[&str] = if shape.quorum {
        &crate::codec::QUORUM_VERBS
    } else {
        &[""]
    };
    for &verb in verbs {
        let (path, id) = if verb.is_empty() {
            (route.path.to_owned(), route.slug.clone())
        } else {
            (
                format!("{}/{verb}", route.path),
                format!("{}_{verb}", route.slug),
            )
        };
        let mut params = params.clone();
        let body = if matches!(verb, "approve" | "execute") {
            object(json!({"payload":input,"digest":digest}))
        } else {
            input.clone()
        };
        let executes = matches!(verb, "" | "execute");
        let result = match verb {
            "plan" => object(
                json!({"digest":digest,"review":object(properties(&shape.review,|name|shape.review_nullable.contains(&name)))}),
            ),
            "approve" => object(
                json!({"digest":digest,"outcome":{"enum":["Recorded","Counted","AlreadyCounted"]}}),
            ),
            _ => {
                params.push(json!({"name":"Idempotency-Key","in":"header","schema":{"type":"string","minLength":1,"maxLength":256}}));
                params.push(json!({"name":"If-Match","in":"header","required":shape.reviewed,"schema":{"type":"string"}}));
                if shape.fresh {
                    params.push(
                        json!({"name":"Worth-Proof","in":"header","schema":{"type":"string"}}),
                    );
                }
                object(json!({"outcome":{"const":"Executed"},"result":output}))
            }
        };
        let mut responses = Map::from_iter([
            (
                "200".into(),
                json!({"description":"Action outcome","content":{"application/json":{"schema":result}}}),
            ),
            ("409".into(), refusal.clone()),
            ("412".into(), refusal.clone()),
            ("default".into(), refusal.clone()),
        ]);
        if executes && shape.reviewed {
            responses.insert("428".into(), refusal.clone());
        }
        if executes && shape.fresh {
            responses.insert("401".into(),json!({"description":"Fresh authentication required",
                "headers":{"WWW-Authenticate":{"schema":{"type":"string","pattern":"^WorthStepUp intent="}}},
                "content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/Problem"}}}}));
        }
        let operation = json!({"operationId":id,"parameters":params,
            "requestBody":{"required":true,"content":{"application/json":{"schema":body}}},"responses":responses});
        if let Value::Object(item) = paths.entry(path).or_insert_with(|| json!({})) {
            item.insert("post".into(), operation);
        }
    }
}

pub(super) fn document(contract: &ClientContract<'_>) -> String {
    let mut paths = Map::new();
    let mut live = Map::new();
    let refusal = json!({"description":"Request refused","content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/Problem"}}}});
    for route in &contract.routes {
        let fields = properties(&route.projection.fields, |_| true);
        let row = object(json!({"id":{"type":"string"},"fields":object(fields.clone())}));
        let (mut params, remaining) = inputs(
            route.path,
            &route.projection.params,
            &[],
            &route.projection.nullable,
        );
        let has_params = route.projection.params.len() > params.len();
        let wire_params = if has_params {
            params.push(json!({"in":"query","name":"params","required":true,"schema":{
                "type":"string","contentEncoding":"base64url","contentMediaType":"application/json","contentSchema":remaining
            }}));
            remaining
        } else {
            json!({"type":"null"})
        };
        live.insert(
            route.live.clone(),
            page(route.path, &row, &fields, &wire_params),
        );
        params.push(json!({"in":"query","name":"cursor","schema":{"type":"string","pattern":"^[A-Za-z0-9_-]+$"}}));
        params.push(json!({"in":"query","name":"limit","schema":{"type":"integer","minimum":1,"maximum":1000}}));
        paths.insert(route.path.to_owned(),json!({"get":{"operationId":route.slug,"parameters":params,
            "responses":{"200":{"description":"Disclosed page or SSE live frames","headers":{"ETag":{"schema":{"type":"string"}}},
                "content":{"text/event-stream":{"schema":{"type":"string"}},"application/json":{"schema":object(json!({"rows":{"type":"array","items":row},"next_cursor":{"type":["string","null"]}}))}}},
            "default":refusal
        }}}));
    }
    for group in &contract.groups {
        live.insert(group.slug.clone(), grouped(group.path, group.key));
    }
    for route in &contract.media {
        paths.insert(route.path.to_owned(), media(route, &refusal));
    }
    for route in &contract.actions {
        post(&mut paths, route, &refusal);
    }
    let problem = json!({"type":"object","required":["type","title","status","code","kind","retryable","fix_hint"],
        "properties":{"type":{"type":"string"},"title":{"type":"string"},"status":{"type":"integer"},
            "code":{"type":"string"},"kind":{"type":"string"},"retryable":{"type":"boolean"},
            "fix_hint":{"type":"string"},"say":{"type":"string"},"refusal":{"type":"string"},"gate_reason":{"type":"string"},"gate_subject":{"type":"string"}}});
    let mut doc = json!({"openapi":"3.1.0","info":{"title":"WORTH","version":"1"},"paths":paths,"components":{"schemas":{"Problem":problem}}});
    if !live.is_empty()
        && let Value::Object(root) = &mut doc
    {
        root.insert("x-worth-live".into(),json!({
            "endpoint":"/ws","encoding":"JSON text","subscriptions":live,
            "description":"Authenticated WebSocket upgrade. One subscription at a time. Quiet and pending send nothing. Resume may return UpToDate. Reset replaces state on resync or lag. Apply deltas in order. Omitted fields stay unchanged, null clears. Purge on Revoked or disconnect before notifying observers.",
            "close":{"1013":"Backpressure","4003":"Revoked","1007":"Malformed frame","1009":"Frame too large"}
        }));
    }
    doc.to_string() + "\n"
}
