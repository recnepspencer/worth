//! The two positional contracts of retained snapshots. Indexes are addressed
//! by slot, derived targets by (declaration number, entity). Deployment owns
//! the executable code behind extractors and producers.

use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, Domain};

use crate::derived::decl_numbers;
use crate::indexes::text_policy;
use crate::schema::{IndexDecl, Schema};
use crate::Error;

#[derive(Clone, Copy)]
pub(super) struct Declarations(pub(super) [u8; 32]);

impl Declarations {
    /// Both sequences start with a u64 count, including empty sequences.
    /// Slot order is implicit. Each slot frames its ordered source aspects
    /// by count (zero for a direct field), then its tag fixes the remaining widths.
    pub(super) fn installed(schema: &Schema) -> Result<Self, Error> {
        let mut hash =
            Derivation::new(Domain::Declarations).u64(usize_to_u64(schema.indexes().len()));
        for index in schema.indexes() {
            let aspect = index.aspect();
            let source = schema.aspect(aspect)?;
            let extracted = schema.extractor(aspect).is_some();
            hash = hash
                .fixed(&source.table().get().to_le_bytes())
                .fixed(&aspect.get().to_le_bytes())
                .u64(usize_to_u64(source.index_sources.len()));
            for input in &source.index_sources {
                hash = hash.fixed(&input.get().to_le_bytes());
            }
            hash = match *index {
                IndexDecl::Ordered { field, .. } => hash.fixed(&[0]).u64(usize_to_u64(field)),
                // A direct grid consumes six Int corners. A projected grid
                // also depends on how many axes its source box encodes.
                IndexDecl::Spatial { .. } => match source.spatial_axes {
                    None => hash.fixed(&[1]),
                    Some(axes) => hash.fixed(&[6, axes]),
                },
                IndexDecl::Text { field, .. } => {
                    let sensitive = text_policy(schema, aspect, field)? == FieldPolicy::Sensitive;
                    hash.fixed(&[2, u8::from(extracted), u8::from(sensitive)])
                        .u64(usize_to_u64(field))
                }
                IndexDecl::Arena { .. } => hash.fixed(&[3]).u64(usize_to_u64(source.width())),
                IndexDecl::Interval { low, high, .. } => hash
                    .fixed(&[4])
                    .u64(usize_to_u64(low))
                    .u64(usize_to_u64(high)),
                IndexDecl::Multikey { .. } => hash
                    .fixed(&[5, u8::from(extracted)])
                    .u64(usize_to_u64(source.width())),
            };
        }
        let outputs = schema.derived();
        let count = usize_to_u64(outputs.len());
        if count > u64::from(u32::MAX) + 1 {
            return Err(Error::Schema("derived declaration ordinal exceeds u32"));
        }
        hash = hash.u64(count);
        for (ordinal, decl) in decl_numbers(outputs) {
            hash = hash
                .fixed(&ordinal.to_le_bytes())
                .fixed(&decl.output().get().to_le_bytes());
        }
        Ok(Self(hash.finish()))
    }

    pub(super) fn require(self, stored: [u8; 32]) -> Result<(), Error> {
        if self.0 != stored {
            return Err(Error::Schema("incompatible index or derived declarations"));
        }
        Ok(())
    }
}
