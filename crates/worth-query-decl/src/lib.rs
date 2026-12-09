//! The consumer declaration facade: everything an application stores,
//! derives and accepts, declared in typed Rust and lowered to one
//! [`SchemaDescriptor`] per row shape.
//!
//! Derives declare entities, records and relations ([`WorthSchema`],
//! [`WorthRecord`]), actions, queries, producers, indexes, naming roles and
//! atomic binary values; [`worth_program!`] lists them with the program's
//! [`BranchAuthorization`]. Fields are addressed through typed handles
//! (`Account::BALANCE` is a [`FieldRef<Account, Counter>`]), so handles of
//! different tables or types never mix.
//!
//! ```
//! use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, Counter, EntityRef};
//! use worth_query_decl::{RebacPolicy, WorthAction, WorthProgram, WorthSchema};
//! #[derive(WorthSchema)]
//! #[worth(entity = "acme.owner")]
//! pub struct Owner { pub name: BoundedString<64> }
//! #[derive(WorthSchema)]
//! #[worth(entity = "acme.account", unique(owner, code))]
//! pub struct Account { pub owner: EntityRef<Owner>, pub code: BoundedString<16>, pub balance: Counter }
//! #[derive(WorthAction)]
//! #[worth(action = "acme.open", writes(Account))]
//! pub struct Open { pub owner: EntityRef<Owner>, pub code: BoundedString<16> }
//! worth_program! {
//!     pub struct Acme;
//!     name: "acme.ledger", entities: [Owner, Account], actions: [Open],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! let program = Acme::declaration()?;
//! assert_eq!(program.schema("acme.account").map(|s| s.fields().len()), Some(3));
//! assert_eq!(Account::BALANCE.name(), "balance");
//! # Ok::<(), worth_query_decl::Error>(())
//! ```

#![forbid(unsafe_code)]

mod decl;
mod error;
mod field;
mod handles;
mod invariant;
mod names;
mod naming;
mod program;
mod row;

pub use decl::{
    ActionDecl, CompareOp, DeleteRule, EntityDecl, Evaluation, GraphLaw, IndexDecl, IndexKind,
    MemoFootprint, OneOfDecl, OrderDecl, OwnerDecl, ParamDecl, ProducerDecl, QueryDecl, RecordDecl,
    RecordPlacement, RelationDecl, RowScope, UniqueDecl, WorthAction, WorthAspect, WorthEntity,
    WorthIndex, WorthOwned, WorthProducer, WorthQuery, WorthRecord, WorthRelation,
};
pub use error::Error;
pub use field::{
    decode_atomic, encode_atomic, BlobField, BoundedString, Counter, DeltaSum, FieldShape,
    FieldType, InlineBytes, MergeLaw, SpatialBox, Summand,
};
pub use handles::{EntityRef, FieldId, FieldRef, IndexRef, RelationRef, SignalRef};
pub use invariant::{
    ChangedKey, KeyChange, Row, RowsAreReadInCheck, RuleDecl, Scope, ScopeRows, ScopeSelect,
    StoredRow, Violation, WorthInvariant,
};
pub use naming::{NameKey, WorthNameDiscriminator, WorthNameRole};
pub use program::{ProgramDecl, ProgramParts, WorthProgram};
pub use row::{FieldDecl, RowSlots, WorthRow};

pub use worth_authz::{
    BranchAuthorization, FieldPolicy, RebacPolicy, RowFilter, RowOrder, SortDirection,
};
pub use worth_id::{EntityId, ScopeKey, TableId};
pub use worth_macros::{
    worth_program, WorthAction, WorthBinaryValue, WorthManagedIndex, WorthMultikeyIndex,
    WorthNameDiscriminator, WorthNameRole, WorthProducer, WorthQuery, WorthRecord, WorthSchema,
};
/// The refusal of a column or key codec, as [`WorthBinaryValue`] impls name it.
pub use worth_value::Error as ValueError;
pub use worth_value::{
    decode_column, decode_key, encode_column, encode_key, BigInt, BlobRef, CanonicalF32,
    CanonicalF64, CivilDate, ColumnReader, ColumnWriter, Decimal, KeyReader, KeyWriter, OrderedKey,
    PersistentNameId, SchemaDescriptor, SecretEnvelope, SecretField, Timestamp, TypeFingerprint,
    Value, ValueKind, WorthBinaryValue,
};

/// The largest column value: a [`WorthBinaryValue`] whose minimum encoding
/// exceeds it does not build.
pub const MAX_COLUMN_BYTES: usize = worth_value::InlineBytes::MAXIMUM_LENGTH;
