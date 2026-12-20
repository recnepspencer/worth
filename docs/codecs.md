# Stored value codecs

Every stored field value that is not a built-in scalar is a
`#[derive(WorthBinaryValue)]` type. The derive writes the codec, the type
fingerprint and the `FieldType` impl. This page covers the parts of that
codec that outlive one release: evolving a layout, opaque payloads, and the
seal on fingerprints. For declaring fields, see
[build-an-application.md](build-an-application.md). The owners are listed in
[primitives.md](primitives.md#9-wire-codecs-ordered-keys-and-page-formats).

## Column bytes

A column is the value's 8-byte wire tag, then its fields in declaration
order, little-endian. The wire tag folds the namespace, the version and the
digest of every field's own fingerprint. A reader refuses bytes whose tag
names another type or layout, even when the field layout is identical.

`decode_admitted` is the strict, canonical decoder. It admits only the
current layout, at the top and in every nested frame, and every byte string
it accepts is exactly `encode_column` of the value it returns. Stored field
reads use `decode_evolved`, which also admits the earlier layouts a type
declares. Writing a value always writes its current layout.

## Evolving a layout

Add fields only at the end, each marked with the version that introduced it,
and raise `version`:

```rust
use worth_query_decl::WorthBinaryValue;

fn calibrated() -> u16 { 7 }

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.reading", version = 3)]
pub struct Reading {
    pub celsius: i64,
    #[worth(since = 2)]
    pub humidity: u8,                 // filled with `u8::default()` from v1
    #[worth(since = 3, default = "calibrated")]
    pub sensor: u16,                  // filled with `calibrated()` from v1 and v2
}
```

The derive refuses, at compile time:

- `since` outside `2..=version`, and `default` without `since`;
- a `since` lower than the one before it;
- a field without `since` after one with it;
- a `since` field whose type is not `Default` and that names no `default`.

It emits `ADMITTED_HISTORICAL`, one `(version, TypeFingerprint)` per earlier
layout, and a `decode_layout` that reads each. The earliest admitted layout
is the version just before the first `since`, so a type whose `version` was
raised for a breaking change still refuses the versions before it. Fields
are never removed, renamed, reordered or retyped: an earlier layout with a
field of another type has another fingerprint and is refused.

### Frames

A layout with a `since` field is *framed*. Nested inside another value, or
as an element of a `Vec`, `Option` or map, a framed value is written as:

| Bytes | Content |
|---|---|
| 4 | `u32` length of what follows |
| 8 | the layout's wire tag |
| length − 8 | the layout's fields |

The reader admits the length against the remaining input and the decode
budget before reading the frame, and refuses a frame its layout does not
consume exactly (`TrailingBytes`). The tag selects the layout, so one column
may hold a `Vec` whose elements were written by different versions.

An enclosing type's wire tag folds a framed child by its *lineage*, the
child's namespace, not by its current wire tag. A parent's wire tag
therefore does not change when a child gains a field. Its identity does:
`identity_tag`, the schema digest and fingerprint equality fold every
field's complete type. Field references, memo keys and naming labels use
the identity, so `Option<Gauge<u16>>` and `Option<Gauge<u32>>` are
different field types even though their wire tags coincide.

Upgrade boundary: making a type framed changes how it nests. A value that
holds it, written before its first `since` field, is refused loudly after
the upgrade. A top-level column of the type is still admitted. Add the first
`since` field before nesting the type in stored values.

### Comparing evolving values

A value written in an earlier layout reads back upgraded but stays stored as
written, so its bytes differ from those of the value it reads as. A field
whose type evolves, or holds an evolving type anywhere inside it
(`TypeFingerprint::evolves`), is therefore never compared or ordered by
its stored bytes:

- a query parameter on it (`==`, `!=`, `IN`) or a sort key (`order_by`) is
  refused at assembly;
- filters, derived formulas and manual merge conditions cannot read it;
- `expect_field` on it does not build; expect the row's stamp instead;
- `Live::group_by` on it does not build: buckets are keyed by bytes.

Read the field and compare the values. The identity of an evolving type
(`TypeFingerprint::identity_tag`) folds its evolution schedule, so an
otherwise identical type that does not evolve is another type and cannot
name the field. Nor can a row type that only shares a registered entity's
name, and so its table: a live view of a query over it does not open, and
`expect_field` through it refuses unless the field reference names the
registered field's own type (`Error::Unsupported`). Every typed
door to a query (a pinned snapshot's or an action's query, a memo reading's
query, a live view, a stream controller's immediate pages) evaluates the
query registered under its name, so it refuses before reading unless the
row type it reads names that query's entity's table and declares its field
types, position by position (`query::registered`). A merge or diff sees a value
rewritten in the current layout as changed.

## Opaque payloads

A namespaced byte payload whose format WORTH does not interpret, such as an
iCalendar body or a signed blob from another system, is a newtype over
`Vec<u8>`:

```rust
use worth_query_decl::WorthBinaryValue;

#[derive(WorthBinaryValue)]
#[worth(opaque(namespace = "acme.ics", layout = 1, max_bytes = 4096))]
pub struct RawIcs(pub Vec<u8>);
```

Any other shape is refused at compile time: a named field, a second field,
generics, or an element type other than `u8`. `max_bytes` must be at least 1
and at most `ColumnWriter::MAX_OPAQUE_BYTES`, the column bound less a wire
tag and a length. Encoding refuses a longer payload, or one that would take
the column past its bound with what it already holds, before reserving or
copying any of it. Decoding refuses a longer length prefix before reserving
memory. The
namespace, layout and bound are part of the fingerprint. The schema
descriptor records them as the field's `OpaqueLayout`, including through
`Option`. Store payloads larger than a column in a `BlobField`.

## Sealed fingerprints

`TypeFingerprint` has no public constructor. The derive and the built-in
field types fold it through `#[doc(hidden)]` `__derived_*` functions, and
`FieldType` requires the hidden `__DerivedFieldMarker`, which the derive
emits. Application code should derive both. These hidden items are not a
compile-time seal: code that names them compiles. The app guard refuses
them in an app: `macro-private` refuses the hidden names, and
`manual-codec` refuses hand-written `WorthBinaryValue` and `FieldType`
impls, fingerprints defined or delegated by hand, and serde byte formats
beside column bytes (`tools/worth_app_guard/README.md`).

The fingerprints of WORTH's own storage records do not change with these
rules. Known-answer tests pin `RootDelta`'s wire tag and the checkpoint
manifest's tag on disk.
