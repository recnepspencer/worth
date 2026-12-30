use super::{Confined, Error};
use worth_query_decl::{
    disclosed_slot, Declares, Disclosed, Entity, EntityRef, FieldRef, FieldType, Producer,
    WorthEntity, WorthProducer,
};

impl<P, W> Confined<'_, P, W> {
    /// Field `field` of row `id` as the reader is disclosed it: one field
    /// aspect read. Under a declared field ceiling only its fields are read,
    /// and the answer moves only when they change. A row that does not
    /// exist, or that the reader may not see, reads every field as absent.
    #[inline]
    pub fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.field::<E, T, I>(id, field)
    }
    /// The settled output on an admitted subject, tracked independently
    /// of any declared authored fields.
    #[inline]
    pub fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error>
    where
        P: Declares<Producer, Pr> + Declares<Entity, E>,
    {
        self.inner.produced::<Pr, E>(subject)
    }
}

impl super::ConfinedCore<'_> {
    fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), &[field.index()])?;
            let slot = self.snapshot.disclosed_field(id, field.index())?;
            Ok(disclosed_slot(slot.as_ref(), field.name())?)
        })
    }

    fn produced<Pr: WorthProducer, E: WorthEntity>(
        &self,
        subject: EntityRef<E>,
    ) -> Result<Option<Pr::Output>, Error> {
        self.call.read(|| {
            self.admit_fields(E::ROW_NAME, &[])?;
            let pinned = self.snapshot.pinned()?;
            let (table, aspect) = pinned.core.lowered.produced(Pr::NAME)?;
            if table == subject.id().table() {
                self.record_aspect(subject.id(), aspect);
                self.call.evidence.borrow_mut().observe(
                    pinned,
                    worth_relational::RecordedRead::Output {
                        producer: Pr::NAME,
                        row: subject.id(),
                        aspect,
                    },
                );
            }
            self.snapshot.produced::<Pr>(subject.id(), None)
        })
    }
}

impl<P, W> Confined<'_, P, W> {
    /// Record only the owner until disclosure admits the entire group.
    ///
    /// `reductions(Total)` supplies its source rows, but `memo(Item::PRICE)`
    /// limits the recipe to individual fields. A group also depends on
    /// membership and order. Omit that field ceiling or ask another recipe
    /// that declares the reduction without a ceiling.
    pub fn reduced<R: worth_query_decl::WorthReduction>(
        &self,
        at: &worth_query_decl::GroupRef<R::Group>,
    ) -> Result<worth_value::Reduced<R::Summary>, Error>
    where
        P: Declares<worth_query_decl::Reduction, R>,
    {
        use worth_relational::{FieldSelection, RecordedRead};
        let inner = &self.inner;
        inner.call.read(|| {
            let decl = worth_query_decl::ReductionDecl::of::<R>();
            let owner = at.owner().id();
            let explicit = inner.reads.reductions.contains(&decl);
            let row = if explicit {
                decl.owner.name()
            } else {
                decl.row.name()
            };
            // A named reduction supplies its own rows.
            if explicit && inner.reads.fields.is_some() {
                return Err(Error::OutsideFootprint {
                    reading: inner.reads.recipe,
                    row,
                    reduction: Some(decl.name),
                });
            }
            if !explicit {
                inner.admit(row)?;
            }
            let pin = inner.snapshot.pinned()?;
            inner.call.evidence.borrow_mut().observe(
                pin,
                RecordedRead::Row {
                    row: owner,
                    aspects: FieldSelection::Fields(Default::default()),
                },
            );
            let result = inner.snapshot.reduced::<R>(at)?;
            if matches!(&result, worth_value::Reduced::Complete(_)) {
                let table = decl.row.table();
                let layout = pin.core.lowered.layout(table)?;
                let columns = std::iter::once(&decl.via)
                    .chain(decl.keys)
                    .chain(decl.order)
                    .chain(decl.leaf)
                    .map(|&i| layout.aspect_of(usize::from(i)))
                    .collect::<Result<_, _>>()?;
                inner.call.evidence.borrow_mut().observe(
                    pin,
                    RecordedRead::Table {
                        table,
                        aspects: FieldSelection::Fields(columns),
                        outputs: Default::default(),
                    },
                );
            }
            Ok(result)
        })
    }
}
