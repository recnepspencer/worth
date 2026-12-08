//! Mutually authenticated networking for WORTH application Homes.

mod client;
mod daemon;
pub mod facade;
mod mtls;
mod projection;
mod wire;

#[cfg(doctest)]
#[doc = include_str!("../../../../../docs/build-a-web-service.md")]
pub mod web_service {}
