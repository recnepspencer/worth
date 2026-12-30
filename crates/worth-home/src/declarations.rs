//! A retained snapshot belongs to one program. Indexes are addressed
//! by slot, derived targets by (output aspect, entity), and edges by
//! relation kind, whose declared ends decide what they mean. Deployment owns
//! the executable code behind extractors and producers.

use std::{collections::BTreeMap, sync::Arc};

use worth_authz::FieldPolicy;
use worth_id::{usize_to_u64, Derivation, Domain};

use crate::Error;
use worth_relational::decl_numbers;
use worth_relational::text_policy;
use worth_relational::{DeclarationBinding, Genesis, RelationEnds, RootDelta};
use worth_relational::{DerivedDecl, IndexDecl, Order, Schema};

#[derive(Clone)]
pub(super) struct Declarations {
    pub(super) binding: DeclarationBinding,
    pub(super) digest: [u8; 32],
    ownership: Vec<TerminalOwnership>,
    pub(super) relations: Arc<[RelationEnds]>,
    pub(super) footprints: Option<[u8; 32]>,
}

#[derive(Clone)]
struct TerminalOwnership {
    output: u32,
    tables: Vec<u32>,
    links: Vec<u32>,
}

impl Declarations {
    /// Both sequences start with a u64 count, including empty sequences.
    /// Slot order is implicit. Each slot frames its ordered source aspects
    /// by count (zero for a direct field), then its tag fixes the remaining widths.
    pub(super) fn installed(schema: &Schema) -> Result<Self, Error> {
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
                IndexDecl::GroupSum { unit, .. } => {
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
        let outputs = schema.derived();
        let fixed = || outputs.iter().filter(|d| d.terminal_stage().is_none());
        hash = hash.u64(usize_to_u64(fixed().count()));
        for decl in fixed() {
            hash = bind_output(schema, decl, hash)?;
            hash = match decl.order() {
                Order::Unranked => hash.fixed(&[0]),
                Order::Index(field) => hash.fixed(&[1]).fixed(&field.get().to_le_bytes()),
                Order::Ranked { field, owner, .. } => hash
                    .fixed(&[2])
                    .fixed(&field.get().to_le_bytes())
                    .fixed(&owner.get().to_le_bytes()),
            };
        }
        let mut terminals = BTreeMap::new();
        let mut ownership = Vec::new();
        for (output, decl) in decl_numbers(outputs).filter(|(_, d)| d.terminal_stage().is_some()) {
            let layout = bind_output(schema, decl, Derivation::new(Domain::Declarations))?.finish();
            let predecessors = decl.predecessors().iter().map(|id| id.get()).collect();
            terminals.insert(output, (layout, predecessors));
            let tables = std::iter::once(schema.derived_table(decl)?)
                .chain(decl.emission_tables().iter().copied())
                .map(|t| t.get())
                .collect();
            ownership.push(TerminalOwnership {
                output,
                tables,
                links: decl.emission_links().to_vec(),
            });
        }
        // Keep the program independently comparable so a layout change
        // retains its own refusal. No second frame means an unnamed schema,
        // distinct even from a supplied empty name. Versions may roll forward.
        let program = Derivation::new(Domain::Name).framed(b"program");
        let identity = match schema.program_name() {
            Some(name) => program.framed(name.as_bytes()),
            None => program,
        };
        // A program image predating scope declarations cannot certify
        // that every historical placement has a governance entry.
        if schema.program_name().is_some() {
            hash = hash.fixed(b"disclosure-scopes-v1");
        }
        hash = schema.bind_freezes(hash);
        let binding = DeclarationBinding {
            program: identity.finish(),
            layout: schema.bind_links(hash).finish(),
            tables: schema.tables().iter().map(|t| t.get()).collect(),
            terminals,
        };
        let layout_digest = Self::layout_digest(&binding);
        // Scheduling metadata may change without invalidating durable
        // outputs or WAL records. Bind the cache separately to both.
        // Scoped box unions use four words per corner in reverse postings.
        let mut digest = Derivation::new(Domain::Declarations)
            .fixed(b"footprints-v5")
            .fixed(&binding.program)
            .fixed(&layout_digest);
        let mut present = false;
        for (output, decl) in decl_numbers(outputs) {
            if decl.is_global_barrier() {
                present = true;
                digest = digest.fixed(&output.to_le_bytes()).fixed(&[0]);
            } else if let Some((field, version)) = decl.footprint_binding() {
                present = true;
                digest = digest
                    .fixed(&output.to_le_bytes())
                    .fixed(&[1])
                    .fixed(&schema.derived_table(decl)?.get().to_le_bytes())
                    .fixed(&field.get().to_le_bytes())
                    .u64(version);
            }
        }
        Ok(Self {
            binding,
            digest: layout_digest,
            ownership,
            relations: schema.relation_ends().into(),
            footprints: present.then(|| digest.finish()),
        })
    }

    /// A receipt identifies the exact installation that exported its base.
    pub(super) fn layout_digest(binding: &DeclarationBinding) -> [u8; 32] {
        let mut full = Derivation::new(Domain::Declarations).fixed(&binding.layout);
        for (output, (layout, _)) in &binding.terminals {
            full = full.fixed(&output.to_le_bytes()).fixed(layout);
        }
        full.finish()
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
        let current = &self.binding;
        if current.program != stored.program {
            return Err(Error::Schema("incompatible program name"));
        }
        // A new writer cannot assume ownership of any retained table
        // or relation, or leave an existing subject without an output.
        let overlaps = self.ownership.iter().any(|writer| {
            !stored.terminals.contains_key(&writer.output)
                && (writer.tables.iter().any(|t| stored.tables.contains(t))
                    || relations
                        .iter()
                        .any(|(kind, _)| writer.links.contains(kind)))
        });
        if !stored.tables.is_subset(&current.tables)
            || current.layout != stored.layout
            || overlaps
            || stored
                .terminals
                .iter()
                .any(|(output, binding)| current.terminals.get(output) != Some(binding))
        {
            return Err(Error::Schema("incompatible index or derived declarations"));
        }
        let declared = |ends| self.relations.binary_search(ends).is_ok();
        if !relations.iter().all(declared) {
            return Err(Error::Schema("incompatible relation declarations"));
        }
        Ok(())
    }
}

fn bind_output(
    schema: &Schema,
    decl: &DerivedDecl,
    mut hash: Derivation,
) -> Result<Derivation, Error> {
    let output = decl.output().get();
    hash = hash
        .fixed(&output.to_le_bytes())
        .fixed(&decl.version().to_le_bytes())
        .u64(usize_to_u64(decl.predecessors().len()));
    for source in decl.predecessors() {
        hash = hash.fixed(&source.get().to_le_bytes());
    }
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
        hash = input.bind(schema, output, hash)?;
    }

    if decl.keyed() {
        hash = hash
            .fixed(b"emits-v6")
            .fixed(&[u8::from(decl.discloses_emissions())])
            .fixed(&schema.derived_table(decl)?.get().to_le_bytes())
            .u64(usize_to_u64(decl.emission_tables().len()))
            .u64(usize_to_u64(decl.emission_links().len()));
        for kind in decl.emission_links() {
            hash = hash.fixed(&kind.to_le_bytes());
        }
        for table in decl.emission_tables() {
            hash = hash.fixed(&table.get().to_le_bytes());
        }
    }
    Ok(hash)
}
