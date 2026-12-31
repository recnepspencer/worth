//! One value model, one schema descriptor and law vocabulary, and the
//! canonical binary codecs every stored byte goes through, plus the
//! secret-custody and clock leaves that values depend on.
//!
//! Column bytes are little-endian, carry their type's compile-time
//! fingerprint, and obey Law 17: `decode(encode(v)) == Ok(v)` within the
//! reader's [`DecodeBudget`], and every
//! accepted byte string is the canonical encoding of what it decodes to.
//! Ordered index keys are a separate big-endian grammar that cannot be mixed
//! with columns.
//!
//! ```
//! use worth_value::{decode_admitted, DecodeBudget, encode_column, ColumnReader, ColumnWriter, Error};
//! use worth_value::{TypeFingerprint, WorthBinaryValue};
//!
//! #[derive(Debug, PartialEq)]
//! struct Point { x: i64, y: i64 }
//! impl WorthBinaryValue for Point {
//!     const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("acme.point", 1)
//!         .__derived_field("x", i64::FINGERPRINT).__derived_field("y", i64::FINGERPRINT);
//!     const MIN_WIRE_BYTES: usize = 16;
//!     fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
//!         out.write(&self.x)?;
//!         out.write(&self.y)
//!     }
//!     fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
//!         Ok(Point { x: input.read()?, y: input.read()? })
//!     }
//! }
//! let bytes = encode_column(&Point { x: 3, y: -4 })?;
//! assert_eq!(bytes.decode()?, Point { x: 3, y: -4 });
//! assert!(matches!(decode_admitted::<(i64, i64)>(bytes.as_bytes(), DecodeBudget::STORED), Err(Error::FingerprintMismatch { .. })));
//! # Ok::<(), Error>(())
//! ```

#![forbid(unsafe_code)]

// Share one macro module in ordinary builds. Each standalone Verus root
// mounts the same file when verified outside this crate.
#[macro_use]
#[path = "../../../tools/verus/verus_macros.rs"]
mod verus_macros;

mod clock;
mod codec;
mod error;
mod footprint;
mod key_range;
pub use footprint::{
    footprint_edges, Footprint, FootprintBounds, FootprintCover, FootprintLane, FootprintWire,
    RankedFootprint,
};
mod scalar;
mod schema;
mod secrets;
mod summary;
mod value;

pub use clock::{Clock, ManualClock, MonotonicInstant, SystemClock};
pub use codec::{
    decode_admitted, decode_evolved, decode_key, encode_column, encode_key, ColumnBytes,
    ColumnReader, ColumnWriter, DecodeBudget, KeyBytes, KeyReader, KeyWriter, OrderedKey,
    References, TypeFingerprint, WorthBinaryValue,
};
pub use error::Error;
pub use key_range::KeyRange;
pub use scalar::{
    BigInt, BlobRef, CanonicalF32, CanonicalF64, CivilDate, Decimal, PersistentNameId, RawBytes,
    Timestamp,
};
pub use schema::{
    validate_follow_route, ChangedRow, ContinuityRule, DeleteRule, EdgeDirection, FieldDescriptor,
    FollowRouteFault, GraphBreach, GraphLaw, InvariantScope, MergeLaw, OpaqueLayout, RefMove,
    SchemaDescriptor, MAX_FOLLOW_HOPS,
};
pub use secrets::{
    reveal_secret, rotate_secret, seal_secret, CipherSuite, DataKey, KeyProvider, KeyVersion,
    KmsScope, LocalKmsProvider, MasterKey, PreparedSeal, RevealedSecret, SecretBinding,
    SecretDigest, SecretEnvelope, SecretField, SecretInput, SecretSummary,
};
pub use summary::{
    summary_wire_bound, ExactSum, FoldDisclosure, FoldLaw, FoldMode, FoldTypes, Reduced,
    WorthSummary, MAX_SUMMARY_BYTES,
};
pub use value::{Value, ValueKind};
