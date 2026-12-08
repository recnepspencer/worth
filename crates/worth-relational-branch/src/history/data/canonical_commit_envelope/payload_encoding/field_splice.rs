//! Encode each envelope field value once and splice it into the artifact map.
//!
//! The Original v4 tuple and the Authoritative artifact map carry the same
//! field values under different framing. MessagePack frames a tuple as an
//! array header followed by its elements, and a named struct as a map header
//! followed by `key, value` pairs; a value's bytes never depend on where it
//! sits. The tuple writer therefore records where each shared value's bytes
//! landed, and the artifact writer copies those exact bytes after its own
//! header and key instead of serializing the envelope a second time. Every
//! header, key and unshared value is still produced by `rmp_serde`.
use crate::schema::data::SchemaAuthoritySnapshot;
use serde::ser::{SerializeStruct as _, SerializeTuple as _};
use serde::Serialize;
use std::io::Write;

/// The envelope field values both projections carry. Optional values are
/// recorded as the tuple's `Option`, whose `Some` bytes are its inner value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadField {
    Commit,
    BranchContext,
    BranchCellCheckpoint,
    AuthorityKind,
    IndexDefinitionDelta,
    CallerAssociation,
    RequiredOutputCodecRetirements,
    RequiredOutputOrigin,
    ProducerCascadeRetirement,
    AuthoredCascadeRetirement,
    AuthoredCascadeRestoration,
    CoupledAuthoredPublication,
    HistoricalOutputSelection,
    RequiredOutputMaterialization,
    AuthoredIndexWrites,
    SchemaVersion,
    SchemaTransition,
    SchemaContinuationDescriptor,
    SchemaReconciliationDescriptor,
    DescriptorSemanticsVersion,
    Content,
    MergedPlan,
    SymbolTexts,
    RevisionSymbolReferences,
    RecordAllocations,
    Patch,
    DescriptiveTouches,
    Lineage,
    SemanticResult,
    CancelledRecordAllocations,
}

const FIELDS: usize = PayloadField::CancelledRecordAllocations as usize + 1;

/// Where each shared value's bytes sit in one encoded Original payload.
/// `None` marks a value the tuple did not write (an absent cancelled slot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadFieldSpans([Option<(usize, usize)>; FIELDS]);

impl PayloadFieldSpans {
    pub fn span(&self, field: PayloadField) -> Option<std::ops::Range<usize>> {
        self.0[field as usize].map(|(start, end)| start..end)
    }
}

/// Exactly one MessagePack array (tuple) or map (named struct) header.
struct Header {
    len: usize,
    map: bool,
}

impl Serialize for Header {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.map {
            serializer.serialize_struct("", self.len)?.end()
        } else {
            serializer.serialize_tuple(self.len)?.end()
        }
    }
}

/// Writes the v4 tuple through `rmp_serde`, recording shared value spans.
pub(crate) struct SpanRecorder<'w, W: Write + ?Sized> {
    out: Counted<'w, W>,
    spans: [Option<(usize, usize)>; FIELDS],
}

struct Counted<'w, W: Write + ?Sized> {
    inner: &'w mut W,
    position: usize,
}

impl<W: Write + ?Sized> Write for Counted<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.position = self
            .position
            .checked_add(written)
            .ok_or_else(|| std::io::Error::other("field span exceeds the payload address space"))?;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<'w, W: Write + ?Sized> SpanRecorder<'w, W> {
    pub fn new(inner: &'w mut W) -> Self {
        Self {
            out: Counted { inner, position: 0 },
            spans: [None; FIELDS],
        }
    }

    pub fn tuple(&mut self, len: usize) -> Result<(), rmp_serde::encode::Error> {
        rmp_serde::encode::write_named(&mut self.out, &Header { len, map: false })
    }

    pub fn owned<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
    ) -> Result<(), rmp_serde::encode::Error> {
        rmp_serde::encode::write_named(&mut self.out, value)
    }

    pub fn shared<T: Serialize + ?Sized>(
        &mut self,
        field: PayloadField,
        value: &T,
    ) -> Result<(), rmp_serde::encode::Error> {
        let start = self.out.position;
        rmp_serde::encode::write_named(&mut self.out, value)?;
        let end = self.out.position;
        self.spans[field as usize] = Some((start, end));
        Ok(())
    }

    pub fn finish(self) -> PayloadFieldSpans {
        PayloadFieldSpans(self.spans)
    }
}

/// One emitted field of a named envelope projection, in wire order.
pub(crate) trait WireFieldSink {
    type Error;
    fn schema_authority(&mut self, value: &SchemaAuthoritySnapshot) -> Result<(), Self::Error> {
        self.owned("schema_authority", value)
    }
    fn owned<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error>;
    fn shared<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        field: PayloadField,
        value: &T,
    ) -> Result<(), Self::Error>;
}

/// Writes a named projection map whose shared values come from `payload`.
pub(crate) struct WireSplice<'a, W: Write + ?Sized> {
    pub payload: &'a [u8],
    pub spans: &'a PayloadFieldSpans,
    pub out: &'a mut W,
}

impl<W: Write + ?Sized> WireSplice<'_, W> {
    pub fn map(&mut self, len: usize) -> Result<(), rmp_serde::encode::Error> {
        rmp_serde::encode::write_named(self.out, &Header { len, map: true })
    }
}

impl<W: Write + ?Sized> WireFieldSink for WireSplice<'_, W> {
    type Error = rmp_serde::encode::Error;

    fn schema_authority(&mut self, value: &SchemaAuthoritySnapshot) -> Result<(), Self::Error> {
        let Some(bytes) = value.authored_artifact_schema_wire_if_retained() else {
            return self.owned("schema_authority", value);
        };
        rmp_serde::encode::write_named(self.out, "schema_authority")?;
        self.out
            .write_all(bytes)
            .map_err(<rmp_serde::encode::Error as serde::ser::Error>::custom)
    }

    fn owned<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        rmp_serde::encode::write_named(self.out, key)?;
        rmp_serde::encode::write_named(self.out, value)
    }

    fn shared<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        field: PayloadField,
        _value: &T,
    ) -> Result<(), Self::Error> {
        // Fail closed: a projection field the tuple never wrote has no bytes.
        let bytes = self
            .spans
            .span(field)
            .and_then(|span| self.payload.get(span))
            .ok_or_else(|| {
                rmp_serde::encode::Error::Syntax(format!("unrecorded payload field {field:?}"))
            })?;
        rmp_serde::encode::write_named(self.out, key)?;
        self.out
            .write_all(bytes)
            .map_err(<rmp_serde::encode::Error as serde::ser::Error>::custom)
    }
}

/// Serializer-driven sink: the ordinary `rmp_serde`/serde struct path.
pub(crate) struct StructSink<'a, F>(pub &'a mut F);

impl<F: serde::ser::SerializeStruct> WireFieldSink for StructSink<'_, F> {
    type Error = F::Error;

    fn owned<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.0.serialize_field(key, value)
    }

    fn shared<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        _field: PayloadField,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.0.serialize_field(key, value)
    }
}

#[cfg(test)]
#[path = "field_splice_tests.rs"]
mod tests;
