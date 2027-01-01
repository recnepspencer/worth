#[path = "ui/program.rs"]
#[allow(dead_code)]
mod ui_program;

use ui_program::{Order, Stock, Store};
use worth_http::{Error, WorthHttpRouter};
use worth_query_decl::Timestamp;

#[test]
fn only_declared_operations_mount_and_protocol_handlers_get_no_session() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/foreign.rs");
    cases.compile_fail("tests/suite/ui/expose_*.rs");
    cases.compile_fail("tests/suite/ui/protocol_session.rs");
    cases.compile_fail("tests/suite/ui/field_bearing_media_action.rs");
}

#[test]
fn declared_operations_and_protocol_routes_mount_through_the_public_router() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    routes.query::<Stock>("/items")?;
    routes.action::<Order>("/order")?;
    routes.protocol_route(http::Method::POST, "/hook", 16, |head, body, now| {
        let _: (&http::request::Parts, bytes::Bytes, Timestamp) = (head, body.clone(), now);
        Ok(http::Response::new(body))
    })?;
    Ok(())
}

macro_rules! inventory {
    ($module:ident,$ty:ty,$($attr:meta),*) => {
        mod $module {
            use worth_query_decl::{worth_program,BranchAuthorization, RebacPolicy,WorthEntity,WorthQuery};
            #[derive(WorthEntity)]
            #[worth(name="stock.row")]
            pub struct Row {$(#[$attr])* pub quantity:$ty}
            #[derive(WorthQuery)]
            #[worth(name="stock.list",from=Row,public,order_by(quantity))]
            pub struct List;
            worth_program!{
                pub struct Inventory;
                name:"stock",
                declare:[Row,List],
                authorization:BranchAuthorization::all_from(RebacPolicy::new()),
                expose Free at "/v1" {read List => "items"}
                expose Pinned at "/v1", contract = "tests/suite/pin.json" {read List => "items"}
            }
        }
    }
}
inventory!(renamed, u32,);
inventory!(preserved, u32, worth(wire = "prior"));
inventory!(retyped, i64, worth(wire = "prior"));

#[test]
fn pinned_contract_names_the_renamed_field_and_preserves_it_only_at_the_old_wire_type(
) -> Result<(), Error> {
    assert!(renamed::Free::wire_contract()?.contains("quantity"));
    let error = renamed::Pinned::wire_contract()
        .err()
        .ok_or(Error::Configuration)?
        .to_string();
    assert!(
        error.contains("fields.prior")
            && error.contains("quantity")
            && error.contains(r#"#[worth(wire = "prior")]"#),
        "{error}"
    );
    assert_eq!(
        preserved::Pinned::wire_contract()?,
        include_str!("pin.json")
    );
    assert_eq!(
        preserved::Free::wire_contract()?,
        preserved::Pinned::wire_contract()?
    );
    let error = retyped::Pinned::wire_contract()
        .err()
        .ok_or(Error::Configuration)?
        .to_string();
    assert!(
        error.contains("fields.prior") && error.contains("U32") && error.contains("Signed"),
        "{error}"
    );
    assert!(retyped::Free::wire_contract()?.contains("Signed"));
    Ok(())
}
