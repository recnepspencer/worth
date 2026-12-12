use super::*;
use worth_query_decl::{WorthQuery, WorthSchema};

// Neither the required serde input nor the extra serialized output field
// belongs to this mount. The empty wire record must round-trip in both directions.
pub(super) fn mount_empty(routes: &mut WorthHttpRouter<Bank>) -> Test {
    json_record! { struct Empty {} }
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Local {
        required: String,
    }
    impl JsonRecord for Local {
        fn record() -> JsonObject<Self> {
            Empty::record().map(
                |_| Local {
                    required: "local".into(),
                },
                |_| Empty {},
            )
        }
    }
    impl ActionCodec<Update> for Local {
        type Input = Self;
        type Output = Self;
        const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
    }
    routes.action::<Update, Local>("/local", |_, value| {
        if value.required != "local" {
            return Err(Error::Invalid);
        }
        Ok(Local {
            required: "extra".into(),
        })
    })?;
    Ok(())
}

#[test]
fn empty_wire_record_is_independent_of_local_serde_fields() -> Test {
    let mut routes = WorthHttpRouter::<Bank>::new();
    mount_empty(&mut routes)?;
    let contract = routes.client_contract()?;
    let spec = contract.plan(ClientTarget::OpenApi)?;
    let doc: Value = serde_json::from_str(spec.files().get("openapi.json").ok_or("spec")?)?;
    let post = doc.pointer("/paths/~1local/post").ok_or("action")?;
    assert_eq!(
        post.pointer("/requestBody/content/application~1json/schema/properties"),
        Some(&json!({}))
    );
    assert_eq!(
        post.pointer(
            "/responses/200/content/application~1json/schema/oneOf/0/properties/result/properties"
        ),
        Some(&json!({}))
    );
    let server = WorthHttpServer::new(open()?.home, routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    for (body, status) in [("{}", 200), (r#"{"required":"bad"}"#, 400)] {
        let id = reactor.connect(None)?;
        let reply = step(&mut reactor, id, &request("POST", "/local", "", body))?;
        assert!(reply.starts_with(format!("HTTP/1.1 {status} ").as_bytes()));
        if status == 200 {
            let (_, text) = std::str::from_utf8(&reply)?
                .split_once("\r\n\r\n")
                .ok_or("response")?;
            assert_eq!(
                serde_json::from_str::<Value>(text)?.get("result"),
                Some(&json!({}))
            );
        }
    }
    Ok(())
}

json_record! { struct Note {
    #[serde(rename = "__proto__")] extra: Option<String>
} }
json_record! { struct Nested { note: Note } }
json_record! { struct Plain { visible: bool } }
impl ActionCodec<Update> for Note {
    type Input = Nested;
    type Output = Plain;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}
impl ActionCodec<Update> for Plain {
    type Input = Self;
    type Output = Note;
    const JSON: Option<JsonAction<Update, Self>> = Some(JsonAction::of());
}

#[test]
fn prototype_key_is_refused_in_nested_inputs_and_outputs() -> Test {
    let mut input = WorthHttpRouter::<Bank>::new();
    input.action::<Update, Note>("/in", |_, _| Err(Error::Invalid))?;
    let mut output = WorthHttpRouter::<Bank>::new();
    output.action::<Update, Plain>("/out", |_, _| Err(Error::Invalid))?;
    for routes in [input, output] {
        assert!(matches!(
            routes.client_contract(),
            Err(Error::UnsupportedShape {
                method: "POST",
                reason: "__proto__",
                ..
            })
        ));
    }
    Ok(())
}

#[derive(WorthSchema)]
#[worth(entity = "prototype.item")]
struct Item {
    __proto__: bool,
}

#[derive(Default, WorthQuery)]
#[worth(query="prototype.list",from=Item,public,limit=10)]
struct Items;

worth_query_decl::worth_program! {
    struct Directory;
    name:"prototype", entities:[Item], actions:[], queries:[Items],
    authorization:worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new())
}

#[test]
fn prototype_key_is_refused_in_query_fields() -> Test {
    let mut routes = WorthHttpRouter::<Directory>::new();
    routes.query::<Items, Page>("/items")?;
    assert!(matches!(
        routes.client_contract(),
        Err(Error::UnsupportedShape {
            method: "GET",
            path: "/items",
            reason: "__proto__"
        })
    ));
    Ok(())
}
