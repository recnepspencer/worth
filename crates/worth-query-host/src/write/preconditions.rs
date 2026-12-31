//! Preconditions inside an action on a row stamp, deadline, principal, grant,
//! or field value, judged only once the writer is known to observe them.

use worth_authz::DisclosedOptional;
use worth_id::{EntityId, Stamp};
use worth_query_decl::lowering::{
    Declares, Entity, FieldRef, FieldType, ProgramScope, Reads, WorthEntity,
};
use worth_query_decl::EntityRef;
use worth_value::TypeFingerprint;

use super::Draft;
use crate::home::Precondition;
use crate::Error;

impl<P: ProgramScope, A> Draft<'_, P, A> {
    /// Enforce a stamp, deadline, principal, or grant standing precondition
    /// through this attempt's read set and commit fence.
    #[inline]
    pub fn require(&mut self, check: Precondition) -> Result<&mut Self, Error> {
        match check {
            Precondition::Stamp { entity, stamp } => self.inner.expect_stamp_of(entity, stamp)?,
            Precondition::Before(deadline) => self.inner.require_before(deadline)?,
            Precondition::PrincipalActive(principal) => {
                self.inner.require_principal_active(principal)?
            }
            Precondition::GrantStands {
                subject,
                target,
                grant,
                purpose,
            } => self
                .inner
                .require_grant_stands(subject, target, grant, purpose)?,
        }
        Ok(self)
    }

    #[inline]
    pub(crate) fn expect_field_inner<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Reads<E>,
    {
        const {
            assert!(
                !T::IDENTITY.evolves(),
                "expect_field compares stored bytes, and a field holding an evolving type keeps earlier layouts as written; expect the row's stamp instead"
            )
        };
        let expected = match expected {
            Some(value) => value.write_slot()?,
            None => None,
        };
        self.inner
            .expect_cell(id.id(), (field.index(), T::IDENTITY), expected)
    }
}

impl crate::write::DraftCore<'_> {
    fn expect_stamp_of(&mut self, entity: EntityId, stamp: Option<Stamp>) -> Result<(), Error> {
        self.visible(entity)?;
        self.tx.expect_stamp(entity, stamp);
        Ok(())
    }

    fn expect_cell(
        &mut self,
        entity: EntityId,
        (field, identity): (usize, TypeFingerprint),
        expected: Option<worth_value::Value>,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(entity.table())?;
        layout.admit_byte_use(field, identity)?;
        self.visible(entity)?;
        let (aspect, _) = self.core.lowered.field_cell(entity.table(), field)?;
        // Compared only once the writer observes the cell in full, so a
        // precondition never confirms a guess at a withheld value; a
        // withheld cell is never read.
        let disclosed = self.view.fields(entity, &[aspect])?;
        if !matches!(
            disclosed.as_ref().map(|(_, cells)| cells.as_slice()),
            Some([DisclosedOptional::Present(_) | DisclosedOptional::Absent])
        ) {
            // `field_cell` above found the field, so its name is always found.
            let name = layout.fields().get(field).map_or("", |decl| decl.name());
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Withheld { field: name },
            ));
        }
        let slot = layout.slot(field)?;
        // The cell the field is stored as; nothing is the empty cell.
        let cell = expected.map(|value| slot.cell(&value)).transpose()?;
        self.tx
            .expect_cell(entity, aspect, cell.unwrap_or_default());
        Ok(())
    }
}
