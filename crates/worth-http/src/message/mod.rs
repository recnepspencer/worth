//! The request a route handler reads and the response it answers with,
//! the bodies the transport carries, and the hex text of ids on the wire.

mod body;
mod hex;
mod request;
mod response;

pub(crate) use body::{read_bounded, ResponseBody};
pub use hex::{entity_hex, parse_entity_hex};
pub(crate) use hex::{hex, unhex};
pub(crate) use request::RequestHead;
pub use request::RouteRequest;
pub(crate) use response::streamed;
pub use response::HttpResponse;
