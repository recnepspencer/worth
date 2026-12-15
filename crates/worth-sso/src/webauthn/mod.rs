//! Passkeys: WebAuthn ceremonies checked against the relying party, over
//! the canonical CBOR and COSE keys authenticators send.
mod cbor;
pub(crate) mod ceremony;
pub(crate) mod cose;
