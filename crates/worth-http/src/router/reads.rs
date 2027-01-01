//! A native read is one disclosed record. GET and live reset use the
//! same row, keyed by the route and canonical operands.
use super::{
    codec, Methods, PageRequest, Query, Representation, RouteEntry, Source, WorthHttpRouter, BASE,
};
use super::{json, Value};
use crate::{wire, Error};
use base64::Engine as _;
use worth_query_decl::lowering::{Declares, PageSpec, Producer, Query as Listing, WorthRow};
use worth_query_decl::WorthProgram;
use worth_query_host::{Read, Session};

#[doc(hidden)]
pub struct ReadRoute<K>(std::marker::PhantomData<K>);
impl ReadRoute<Listing> {
    pub const fn parameter<Q: PageSpec>(key: &str) -> bool {
        let mut fields = Q::QUERY.param_decls();
        while let [f, rest @ ..] = fields {
            if crate::path_parameter_eq(f.wire_name(), key) {
                return true;
            }
            fields = rest;
        }
        false
    }
    pub fn mount<P: WorthProgram + Declares<Listing, Q>, Q: PageSpec>(
        router: &mut WorthHttpRouter<P>,
        path: &'static str,
    ) -> Result<(), Error> {
        router.query::<Q>(path)
    }
}
impl ReadRoute<Producer> {
    pub const fn parameter<Q: WorthRow>(key: &str) -> bool {
        let mut fields = Q::FIELDS;
        while let [f, rest @ ..] = fields {
            if crate::path_parameter_eq(f.wire_name(), key) {
                return true;
            }
            fields = rest;
        }
        false
    }
    pub fn mount<P, Q>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Producer, Q>,
        Q: Read<P> + WorthRow,
        Q::Output: WorthRow + Clone + Eq + Send,
    {
        let read = move |session: &Session<P>, request: PageRequest| {
            if request.cursor.is_some() {
                return Err(Error::InvalidPage);
            }
            let params = &request.params.0;
            let id = identity(path, params)?;
            let value = session
                .read(codec::decode_action::<Q>(params, Q::PRODUCER.name())?)
                .map_err(worth_query_host::Error::from)?;
            let page = rows(&id, value)?;
            let validator = Representation::new(path, request).etag(
                session.representation_signer(),
                &page,
                None,
            )?;
            Ok((json!({"rows":page,"next_cursor":null}), validator))
        };
        let query = Query::<P> {
            name: Q::PRODUCER.name(),
            projection: codec::native_projection::<Q, Q::Output>(),
            read: Some(Box::new(read)),
            condition: None,
            subscribe: Box::new(move |controller, params, dirty| {
                let id = identity(path, params)?;
                let mut watch = controller.watch(
                    codec::decode_action::<Q>(params, Q::PRODUCER.name())?,
                    move || dirty.publish(()).notify(),
                )?;
                let fence = watch.delivery()?;
                Ok(Source::recorded(fence, move || {
                    let _audience = &controller;
                    let turn = watch.frames()?.accept()?;
                    let boundary = watch.next_wake()?;
                    let change = match turn {
                        worth_query_host::Live::Value(value) => {
                            codec::Change::Page(rows(&id, value)?, None, None)
                        }
                        // A superseded turn asks for an earlier retry. It does
                        // not shorten the accepted value's authority window.
                        worth_query_host::Live::Pending(Some(at))
                            if boundary.is_none_or(|end| at < end) =>
                        {
                            codec::Change::Retry
                        }
                        worth_query_host::Live::Pending(_) => codec::Change::Quiet,
                        worth_query_host::Live::Refused(_) | worth_query_host::Live::Withdrawn => {
                            return Err(Error::Unauthorized)
                        }
                    };
                    Ok((change, boundary))
                }))
            }),
        };
        router.insert(path, RouteEntry::Json(Methods::get(query)))
    }
}

fn identity(path: &str, params: &Value) -> Result<String, Error> {
    let digest = worth_query_decl::lowering::Derivation::new(worth_id::Domain::HttpRepresentation)
        .framed(path.as_bytes())
        .framed(&wire::canonical(params)?)
        .finish();
    Ok(BASE.encode(digest))
}
fn rows<R: WorthRow>(id: &str, row: R) -> Result<Value, Error> {
    Ok(json!([{"id":id,"fields":codec::encode_row(row)?}]))
}
