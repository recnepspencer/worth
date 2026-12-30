//! A retained snapshot belongs to one program. Indexes are addressed
//! by slot, derived targets by (declaration number, entity), and edges by
//! relation kind, whose declared ends decide what they mean. Deployment owns
//! the executable code behind extractors and producers.

use std::{collections::BTreeSet, sync::Arc};

use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, Domain};

use crate::Error;
use worth_relational::decl_numbers;
use worth_relational::text_policy;
use worth_relational::{DeclarationBinding, Genesis, RelationEnds, RootDelta};
use worth_relational::{DerivedDecl, EdgeDirection, IndexDecl, Observed, Order, Reach, Schema};

#[derive(Clone)]
pub(super) struct Declarations {
    /// What the home opened with it counts in.
    pub(super) schema: Schema,
    pub(super) binding: DeclarationBinding,
    pub(super) relations: Arc<[RelationEnds]>,
    pub(super) footprints: Option<[u8; 32]>,
}

impl Declarations {
    /// Both sequences start with a u64 count, including empty sequences.
    /// Slot order is implicit. Each slot frames its ordered source aspects
    /// by count (zero for a direct field), then its tag fixes the remaining widths.
    fn layout(
        schema: &Schema,
        outputs: &[DerivedDecl],
        tables: &BTreeSet<u32>,
    ) -> Result<[u8; 32], Error> {
        let mut hash =
            Derivation::new(Domain::Declarations).u64(usize_to_u64(schema.indexes().len()));
        for (position, index) in schema.indexes().iter().enumerate() {
            let aspect = index.aspect();
            let source = schema.aspect(aspect)?;
            hash = schema.index_binding(hash, aspect)?;
            let extracted = |hash: Derivation| match schema.extractor(aspect) {
                None => hash.fixed(&[0]),
                Some(extractor) => match extractor.binding() {
                    None => hash.fixed(&[1]),
                    Some(binding) => hash.fixed(&[2]).fixed(&binding),
                },
            };
            hash = match *index {
                IndexDecl::Reduction { unit, .. } => {
                    schema.group_binding(hash, position, aspect, unit)?
                }
                IndexDecl::Ordered { field, .. } => hash.fixed(&[0]).u64(usize_to_u64(field)),
                // A direct grid consumes six Int corners. A projected grid
                // also depends on how many axes its source box encodes.
                IndexDecl::Spatial { .. } => match source.spatial_axes() {
                    None => hash.fixed(&[1]),
                    Some(axes) => hash.fixed(&[6, axes]),
                },
                IndexDecl::Text { field, .. } => {
                    let sensitive = text_policy(schema, aspect, field)? == FieldPolicy::Sensitive;
                    extracted(hash.fixed(&[2]))
                        .fixed(&[u8::from(sensitive)])
                        .u64(usize_to_u64(field))
                }
                IndexDecl::Interval { low, high, .. } => hash
                    .fixed(&[4])
                    .u64(usize_to_u64(low))
                    .u64(usize_to_u64(high)),
                IndexDecl::Multikey { .. } => {
                    extracted(hash.fixed(&[5])).u64(usize_to_u64(source.width()))
                }
            };
        }
        // Multiple names can share a slot. Bind the logical definitions as
        // well as the physical trees, before assigning derived ordinals.
        if let Some(indexes) = schema.named_index_binding() {
            hash = hash.fixed(b"named-indexes-v1").fixed(&indexes);
        }
        let count = usize_to_u64(outputs.len());
        if count > u64::from(u32::MAX) + 1 {
            return Err(Error::Schema("derived declaration ordinal exceeds u32"));
        }
        hash = hash.u64(count);
        for (ordinal, decl) in decl_numbers(outputs) {
            hash = hash
                .fixed(&ordinal.to_le_bytes())
                .fixed(&decl.output().get().to_le_bytes())
                .fixed(&schema.derived_table(decl)?.get().to_le_bytes())
                .fixed(&decl.version().to_le_bytes());
            if let Some(path) = decl.path_inputs() {
                hash = hash
                    .fixed(b"path-inputs-v3")
                    .fixed(&path.start.get().to_le_bytes())
                    .fixed(&path.members.get().to_le_bytes())
                    .fixed(&path.inward.to_le_bytes())
                    .fixed(&path.row_version.to_le_bytes())
                    .fixed(&path.depth.to_le_bytes())
                    .fixed(&path.partition.to_le_bytes())
                    .u64(path.terminal.map_or(0, |at| u64::from(at) + 1))
                    .u64(usize_to_u64(path.fields.len()));
                for field in &path.fields {
                    hash = hash.fixed(&field.get().to_le_bytes());
                }
            }
            if let Some(pairs) = decl.pair_inputs() {
                hash = pairs.bind(hash);
            }
            for input in decl.linked_inputs() {
                hash = input.bind(schema, ordinal, hash)?;
            }
        }
        for (ordinal, decl) in decl_numbers(outputs).filter(|(_, d)| d.keyed()) {
            hash = hash
                .fixed(b"emits-v6")
                .fixed(&ordinal.to_le_bytes())
                .u64(usize_to_u64(decl.emission_tables().len()));
            hash = decl
                .bind_emission_keys(hash.framed(b"references-v1"))
                .u64(usize_to_u64(decl.emission_links().len()));
            for kind in decl.emission_links() {
                hash = hash.fixed(&kind.to_le_bytes());
            }
            for table in decl.emission_tables() {
                hash = hash.fixed(&table.get().to_le_bytes());
            }
        }
        hash = hash.fixed(b"producer-plan-v1").u64(count);
        for decl in outputs {
            hash = hash
                .fixed(&decl.output().get().to_le_bytes())
                .fixed(&[
                    u8::from(decl.observes_departures()),
                    u8::from(decl.is_formula()),
                ])
                .fixed(b"typed-refusal-v2");
            hash = match decl.order() {
                Order::Unranked => hash.fixed(&[0]),
                Order::Index(field) => hash.fixed(&[1]).fixed(&field.get().to_le_bytes()),
                Order::Ranked { field, owner } => hash
                    .fixed(&[2])
                    .fixed(&field.get().to_le_bytes())
                    .fixed(&owner.get().to_le_bytes()),
            };
            hash = match decl.footprint_binding() {
                // The input affects value order. Extractor versions belong to
                // the separately invalidated footprint cache below.
                Some((source, _)) => hash.fixed(&[1]).fixed(&source.get().to_le_bytes()),
                None => hash.fixed(&[if decl.is_global_barrier() { 2 } else { 0 }]),
            };
            hash = hash.u64(usize_to_u64(decl.observations().len()));
            for (input, reach) in decl.observations() {
                hash = hash.fixed(&[u8::from(reach == Reach::EarlierRanks)]);
                hash = match input {
                    Observed::Aspect(id) => hash.fixed(&[0]).fixed(&id.get().to_le_bytes()),
                    Observed::Index(id) => hash.fixed(&[1]).fixed(&id.get().to_le_bytes()),
                    Observed::Names(id) => hash.fixed(&[2]).fixed(&id.get().to_le_bytes()),
                    Observed::Edges {
                        relation,
                        direction,
                    } => hash
                        .fixed(&[
                            3,
                            match direction {
                                EdgeDirection::Out => 0,
                                EdgeDirection::In => 1,
                                EdgeDirection::Both => 2,
                            },
                        ])
                        .fixed(&relation.to_le_bytes()),
                };
            }
        }
        // A program image predating scope declarations cannot certify
        // that every historical placement has a governance entry.
        if schema.program_name().is_some() {
            hash = hash.fixed(b"disclosure-scopes-v1");
        }
        if let Some(profile) = schema.profile_binding() {
            hash = hash.fixed(b"structural-v1").fixed(&profile);
        }
        hash = schema.bind_freezes(hash);
        hash = schema
            .bind_links(hash)
            .fixed(b"tables-v1")
            .u64(usize_to_u64(tables.len()));
        for table in tables {
            hash = hash.fixed(&table.to_le_bytes());
        }
        Ok(hash.finish())
    }

    pub(super) fn installed(schema: &Schema) -> Result<Self, Error> {
        // Keep the program independently comparable so a layout change
        // retains its own refusal. No second frame means an unnamed schema,
        // distinct even from a supplied empty name. Versions may roll forward.
        let program = Derivation::new(Domain::Name).framed(b"program");
        let identity = match schema.program_name() {
            Some(name) => program.framed(name.as_bytes()),
            None => program,
        };
        let outputs = schema.derived();
        let tables = schema.tables().iter().map(|table| table.get()).collect();
        let binding = DeclarationBinding {
            program: identity.finish(),
            layout: Self::layout(schema, outputs, &tables)?,
            producers: usize_to_u64(outputs.len()),
            tables,
        };
        // Scheduling metadata may change without invalidating durable
        // outputs or WAL records. Bind the cache separately to both.
        // Scoped box unions use four words per corner in reverse postings.
        let mut digest = Derivation::new(Domain::Declarations)
            .fixed(b"footprints-v5")
            .fixed(&binding.program)
            .fixed(&binding.layout);
        let mut present = false;
        for (ordinal, decl) in decl_numbers(outputs) {
            if decl.is_global_barrier() {
                present = true;
                digest = digest.fixed(&ordinal.to_le_bytes()).fixed(&[0]);
            } else if let Some((field, version)) = decl.footprint_binding() {
                present = true;
                digest = digest
                    .fixed(&ordinal.to_le_bytes())
                    .fixed(&[1])
                    .fixed(&schema.derived_table(decl)?.get().to_le_bytes())
                    .fixed(&field.get().to_le_bytes())
                    .u64(version);
            }
        }
        Ok(Self {
            schema: schema.counting_apart(),
            binding,
            relations: schema.relation_ends().into(),
            footprints: present.then(|| digest.finish()),
        })
    }

    /// The record binding a new incarnation to this program.
    pub(super) fn incarnation(&self, number: u64, bootstrap: Option<Genesis>) -> RootDelta {
        RootDelta::Incarnation {
            number,
            relations: self.relations.to_vec(),
            declarations: self.binding.clone(),
            bootstrap,
        }
    }

    /// Refuses a home written under another program. The ends of each
    /// relation it was written under must be declared unchanged. A kind it
    /// never knew has no edges yet, so a release may add one, but dropping
    /// one is refused: a later release could declare it between other tables.
    pub(super) fn require(
        &self,
        stored: &DeclarationBinding,
        relations: &[RelationEnds],
    ) -> Result<(), Error> {
        if self.binding.program != stored.program {
            return Err(Error::Schema("incompatible program name"));
        }
        if stored != &self.binding && !self.extends(stored, relations)? {
            return Err(Error::Schema("incompatible index or derived declarations"));
        }
        let declared = |ends| self.relations.binary_search(ends).is_ok();
        if !relations.iter().all(declared) {
            return Err(Error::Schema("incompatible relation declarations"));
        }
        Ok(())
    }

    /// Targets name ordinal slots. Recompute the original plan on exactly
    /// those slots before admitting any appended writers. This also checks
    /// the fixed indexes, observations, profiles and emission keys.
    fn extends(
        &self,
        stored: &DeclarationBinding,
        relations: &[RelationEnds],
    ) -> Result<bool, Error> {
        if !stored.tables.is_subset(&self.binding.tables) {
            return Ok(false);
        }
        let Ok(count) = usize::try_from(stored.producers) else {
            return Ok(false);
        };
        let Some((prefix, added)) = self.schema.derived().split_at_checked(count) else {
            return Ok(false);
        };
        if Self::layout(&self.schema, prefix, &stored.tables)? != stored.layout {
            return Ok(false);
        }
        for writer in added {
            let subject = self.schema.derived_table(writer)?;
            if !crate::kernel::admit_writer(
                writer.keyed(),
                stored.tables.contains(&subject.get()),
                writer
                    .emission_tables()
                    .iter()
                    .any(|t| stored.tables.contains(&t.get())),
                relations
                    .iter()
                    .any(|(kind, _)| writer.emission_links().contains(kind)),
            ) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
