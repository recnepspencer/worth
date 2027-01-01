//! Persistent names inside a producer, read exactly as a pinned snapshot
//! reads them and confined as every other producer read is: a holder
//! not disclosed with the subject reads like a name never born. Each
//! holder-index row and lineage record a lookup or resolution consults is
//! a tracked dependency, so the producer re-runs when that name is born,
//! split, merged or retired, and for no naming write elsewhere.

use worth_id::{EntityId, TableId};
use worth_query_decl::lowering::SplitsWith;
use worth_query_decl::lowering::{WorthEntity, WorthNameDiscriminator, WorthNameRole};
use worth_relational::{EntityName, NameSelection, ProducerDefect, ProducerStop, ResolvedName};

use super::reads::Evaluation;
use worth_query_decl::lowering::WorthNamingScheme;

impl Evaluation<'_, '_, '_> {
    pub(super) fn followed<E, T, I>(
        &mut self,
        row: worth_query_decl::EntityRef<E>,
        field: worth_query_decl::lowering::FieldRef<E, worth_query_decl::FollowRef<T>, I>,
    ) -> Result<Followed<worth_query_decl::EntityRef<T>>, ProducerStop>
    where
        E: worth_query_decl::lowering::Follows<I>,
        T: worth_query_decl::lowering::EmittedEntity,
    {
        use super::refusal::codec;
        use worth_query_decl::{
            lowering::{EmittedNames, FieldType},
            EntityRef, NameStanding,
        };
        let layout = self.layout(row)?;
        let denied = |_| ProducerDefect::Undeclared;
        let source = layout
            .fields()
            .get(field.index())
            .ok_or(ProducerDefect::Undeclared)?;
        let (standing, _, within) = source.pick().ok_or(ProducerDefect::Undeclared)?;
        let scheme =
            crate::schema::admit_scheme::<EmittedNames<T>>(&self.inputs.schemes).map_err(denied)?;
        let link = if let Some(via) = within {
            let released = self
                .inputs
                .projections
                .get(&field.id())
                .ok_or(ProducerDefect::Undeclared)?;
            Some((row.id(), layout.aspect_of(via).map_err(denied)?, *released))
        } else {
            None
        };
        let mut reads = self.reads.borrow_mut();
        let cell = reads.get(row.id(), layout.aspect_of(field.index()).map_err(denied)?)?;
        let Some([worth_value::Value::Name(name)]) = cell.as_deref() else {
            return Err(ProducerDefect::MissingRow.into());
        };
        let state = reads.output(row.id(), layout.aspect_of(standing).map_err(denied)?)?;
        let Some([value]) = state.as_deref() else {
            return Ok(Followed::Withheld);
        };
        let state = NameStanding::from_value(value).map_err(codec)?;
        let found = reads.resolve_complete(**name, scheme, link)?;
        Ok(match (state, found) {
            (NameStanding::Live, Some(ResolvedName::Exact(id))) => {
                Followed::Live(EntityRef::new(id).map_err(codec)?)
            }
            (NameStanding::Choose, Some(ResolvedName::Ambiguous { candidates }))
                if candidates.len() >= 2 =>
            {
                let mut candidates = candidates
                    .into_iter()
                    .map(EntityRef::new)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(codec)?;
                candidates.sort_unstable();
                Followed::Broken { candidates }
            }
            (NameStanding::Retired, Some(ResolvedName::Retired { .. })) => Followed::Retired,
            _ => Followed::Withheld,
        })
    }

    /// The live persistent name `entity` holds, if it is a row of an
    /// entity the producer reads, disclosed with the subject and named.
    pub(super) fn name_of<S: WorthNamingScheme>(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<EntityName>, ProducerStop> {
        let declared = entity.table() == TableId::derive(S::SCHEME.entity())
            && self.inputs.declared.contains_key(&entity.table());
        admitted(declared)?;
        self.reads.borrow_mut().name_of(entity)
    }

    /// What `name` names now, through splits, merges and retirement. Every
    /// holder it reaches, live or retired, is a row of an entity the
    /// producer reads: an undeclared one refuses before any of its rows is
    /// read, so a caught refusal depends on nothing of that holder.
    pub(super) fn resolve_name<S: WorthNamingScheme>(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop> {
        self.resolve_stored_name::<S>(name.id().to_bytes(), selection)
    }

    /// Verify a stored entity name and follow its disclosed lineage under
    /// the same read restrictions as [`Self::resolve_name`]. A withheld
    /// root is tracked and refused exactly like an absent one.
    pub(super) fn resolve_stored_name<S: WorthNamingScheme>(
        &mut self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop> {
        let name = worth_value::PersistentNameId::from_bytes(bytes);
        let declared = &self.inputs.declared;
        let admit = |table: TableId| {
            admitted(table == TableId::derive(S::SCHEME.entity()) && declared.contains_key(&table))
        };
        self.reads
            .borrow_mut()
            .resolve_admitting::<worth_relational::OfEntity>(name, selection, &admit)
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. The scheme must be one the
    /// program declares, naming an entity the producer reads.
    pub(super) fn resolve_side<S, D>(
        &mut self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, ProducerStop>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let scheme = crate::schema::admit_scheme::<S>(&self.inputs.schemes)
            .ok()
            .filter(|_| self.declares::<S::Target>())
            .ok_or(ProducerDefect::Undeclared)?;
        let label = self
            .reads
            .borrow_mut()
            .split_label(scheme, role.tag(), side)?;
        self.resolve_name::<S>(name, NameSelection::TypedSide(&label))
    }
}

/// A producer reads names only of rows whose entity it may read.
fn admitted(declared: bool) -> Result<(), ProducerDefect> {
    declared.then_some(()).ok_or(ProducerDefect::Undeclared)
}

/// An exact disclosed resolution, an explicit choice, or no disclosable answer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Followed<T> {
    Live(T),
    Broken { candidates: Vec<T> },
    Retired,
    Withheld,
}

impl<T: worth_value::WorthBinaryValue> worth_value::WorthBinaryValue for Followed<T> {
    const FINGERPRINT: worth_value::TypeFingerprint =
        worth_value::TypeFingerprint::__derived_new("worth.followed", 1)
            .__derived_variant(0, "Live")
            .__derived_field("0", T::FINGERPRINT)
            .__derived_variant(1, "Broken")
            .__derived_field("candidates", Vec::<T>::FINGERPRINT)
            .__derived_variant(2, "Retired")
            .__derived_variant(3, "Withheld");
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut worth_value::ColumnWriter) -> Result<(), worth_value::Error> {
        match self {
            Self::Live(value) => {
                out.write_tag_u8(0);
                out.write(value)?;
            }
            Self::Broken { candidates } => {
                out.write_tag_u8(1);
                out.write(candidates)?;
            }
            Self::Retired => out.write_tag_u8(2),
            Self::Withheld => out.write_tag_u8(3),
        }
        Ok(())
    }

    fn decode(input: &mut worth_value::ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Live(input.read()?)),
            1 => Ok(Self::Broken {
                candidates: input.read()?,
            }),
            2 => Ok(Self::Retired),
            3 => Ok(Self::Withheld),
            tag => Err(worth_value::Error::UnknownTag { tag: tag.into() }),
        }
    }
}
