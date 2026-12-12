use super::{ClientContract, FieldKind, JsonField, Media, Scalar};
use serde_json::{json, Map, Value};

fn schema(kind: Scalar) -> Value {
    match kind {
        Scalar::Bool => json!({"type":"boolean"}),
        Scalar::Text | Scalar::Decimal | Scalar::Entity => json!({"type":"string"}),
        Scalar::I8 => json!({"type":"integer","minimum":i8::MIN,"maximum":i8::MAX}),
        Scalar::I16 => json!({"type":"integer","minimum":i16::MIN,"maximum":i16::MAX}),
        Scalar::U8 => json!({"type":"integer","minimum":0,"maximum":u8::MAX}),
        Scalar::U16 => json!({"type":"integer","minimum":0,"maximum":u16::MAX}),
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

fn page_fields(fields: &[(&str, Scalar)]) -> Value {
    let mut properties = Map::new();
    for &(name, kind) in fields {
        let mut field = schema(kind);
        if let Some(ty) = field.get_mut("type") {
            *ty = json!([ty.take(), "null"]);
        }
        properties.insert(name.to_owned(), field);
    }
    Value::Object(properties)
}

fn action_record(fields: &[JsonField], input: bool) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in fields {
        let mut ty = match &field.kind {
            FieldKind::Scalar(kind) => schema(*kind),
            FieldKind::Record(children) => action_record(children, input),
        };
        if field.nullable {
            ty = json!({"anyOf":[ty,{"type":"null"}]});
        }
        if !input || !field.optional() {
            required.push(field.name);
        }
        properties.insert(field.name.to_owned(), ty);
    }
    json!({"type":"object","additionalProperties":false,"properties":properties,"required":required})
}

fn subscription(path: &str, item: &Value, change: Value) -> Value {
    let cursor = json!({"type":"string"});
    let target = json!({"path":{"const":path},"params":{"type":"null"}});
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

fn page(path: &str, row: &Value, fields: &Value) -> Value {
    let id = json!({"type":"string"});
    let patch =
        json!({"type":"object","minProperties":1,"additionalProperties":false,"properties":fields});
    let changes = json!({"oneOf":[
        object(json!({"Enter":object(json!({"at":schema(Scalar::Unsigned),"row":row}))})),
        object(json!({"Leave":object(json!({"id":id}))})),
        object(json!({"Update":object(json!({"id":id,"patch":patch}))}))
    ]});
    subscription(path, row, changes)
}

fn grouped(path: &str, key: Scalar) -> Value {
    let key = schema(key);
    let signed = schema(Scalar::Signed);
    let bound = json!({"anyOf":[signed,{"type":"null"}]});
    let bucket = object(
        json!({"key":key,"count":schema(Scalar::Unsigned),"sum":signed,"min":bound,"max":bound}),
    );
    let changes = json!({"oneOf":[object(json!({"Upsert":object(json!({"at":schema(Scalar::Unsigned),"bucket":bucket}))})),
        object(json!({"Remove":object(json!({"key":key}))}))]});
    subscription(path, &bucket, changes)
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

pub(super) fn document(contract: &ClientContract<'_>) -> String {
    let mut paths = Map::new();
    let mut live = Map::new();
    let refusal = json!({"description":"Request refused","content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/Problem"}}}});
    for route in &contract.routes {
        let fields = page_fields(&route.projection.fields);
        let row = object(json!({"id":{"type":"string"},"fields":object(fields.clone())}));
        live.insert(route.live.clone(), page(route.path, &row, &fields));
        paths.insert(route.path.to_owned(),json!({"get":{"operationId":route.slug,"responses":{
            "200":{"description":"Disclosed page","headers":{"ETag":{"required":true,"schema":{"type":"string"}}},
                "content":{"application/json":{"schema":{"type":"array","items":row}}}},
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
        let executed = object(
            json!({"outcome":{"const":"Executed"},"result":action_record(&route.shape.output,false)}),
        );
        let replayed = object(
            json!({"outcome":{"const":"Replayed"},"committed":{"const":true},"route":{"const":route.path}}),
        );
        let mut parameters = vec![
            json!({"name":"Idempotency-Key","in":"header","schema":{"type":"string","minLength":1,"maxLength":256}}),
        ];
        if route.shape.conditional {
            parameters.push(json!({"name":"If-Match","in":"header","schema":{"type":"string","pattern":"^\"[!#-~]+\"$"}}));
        }
        let operation = json!({"operationId":route.slug,"parameters":parameters,
            "requestBody":{"required":true,"content":{"application/json":{"schema":action_record(&route.shape.input,true)}}},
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
