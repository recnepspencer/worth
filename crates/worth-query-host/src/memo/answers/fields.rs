use super::{Confined, Error};
use worth_query_decl::{
    lowering::disclosed_slot, CheckVerdict, Declares, Disclosed, Entity, EntityRef, FieldRef,
    FieldType, Producer, SettledProducer, SubjectRef, WorthCheck, WorthComponents, WorthEntity,
    WorthRow, WorthSubject,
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
    pub fn output<Pr: SettledProducer>(
        &self,
        subject: impl SubjectRef<P, Subject = Pr::Subject>,
    ) -> Result<Option<Pr::Output>, Error>
    where
        P: Declares<Producer, Pr>,
    {
        let inner = &self.inner;
        inner.call.read(|| {
            inner.admit_fields(<Pr::Subject as WorthSubject>::Input::ROW_NAME, &[])?;
            let (id, group) = subject.subject()?;
            let pinned = inner.snapshot.pinned()?;
            let (table, aspect) = pinned.core.lowered.output(Pr::PRODUCER.name())?;
            if group.is_some() {
                if !inner.reads.outputs.contains(&Pr::PRODUCER.name()) {
                    return Err(inner.outside(Pr::PRODUCER.name()));
                }
                inner.observe_row(
                    id,
                    worth_relational::FieldSelection::Fields(Default::default()),
                );
                inner.membership::<Pr::Subject>()?;
            }
            inner.snapshot.output::<Pr>(id, group, |row| {
                if table == row.table() {
                    inner.record_aspect(row, aspect);
                    inner.call.evidence.borrow_mut().observe(
                        pinned,
                        worth_relational::RecordedRead::Output {
                            producer: Pr::PRODUCER.name(),
                            row,
                            aspect,
                        },
                    );
                }
            })
        })
    }

    /// Resolve the disclosed component, including dependencies on a miss.
    pub fn component_of<C: WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<worth_query_decl::ComponentRef<C>>, Error>
    where
        P: Declares<Entity, C::Member>,
    {
        let inner = &self.inner;
        inner.call.read(|| {
            inner.observe_fields(member.id(), &[])?;
            // A field on a member does not grant access to its joins.
            // Only an output over this component declares that graph.
            let lowered = &inner.snapshot.pinned()?.core.lowered;
            let table = lowered.group_table(&std::any::TypeId::of::<C>());
            if !inner.reads.outputs.iter().any(|name| {
                lowered
                    .output(name)
                    .is_ok_and(|(output, _)| Some(&output) == table)
            }) {
                return Err(inner.outside(C::NAME));
            }
            let component = inner.snapshot.component_of::<C>(member)?;
            inner.membership::<C>()?;
            Ok(component)
        })
    }

    /// As on a pin, only disclosed evidence can establish a passing check.
    pub fn check<Pr: WorthCheck>(
        &self,
        subject: impl SubjectRef<P, Subject = Pr::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: Declares<Producer, Pr>,
    {
        super::PinnedCore::verdict::<Pr>(self.output::<Pr>(subject))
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

    /// Changes to an address or its label can move a read to a different
    /// incarnation without touching the old output. Membership inputs are
    /// open by construction and consist only of the via, keys and joins.
    fn membership<S: WorthSubject>(&self) -> Result<(), Error> {
        use worth_query_decl::lowering::ComponentJoin;
        use worth_relational::{FieldSelection, RecordedRead};
        let pin = self.snapshot.pinned()?;
        let Some(group) = S::GROUP else { return Ok(()) };
        let observe = |read| self.call.evidence.borrow_mut().observe(pin, read);
        let table = |row: worth_query_decl::EntityDecl, fields: &[u16]| -> Result<(), Error> {
            let via = row
                .disclosure_owner()
                .ok_or(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Undeclared { name: row.name() },
                ))?
                .via();
            let layout = pin.core.lowered.layout(row.table())?;
            let aspects = std::iter::once(via)
                .chain(fields.iter().copied().map(usize::from))
                .map(|i| layout.aspect_of(i))
                .collect::<Result<_, _>>()?;
            observe(RecordedRead::Table {
                table: row.table(),
                aspects: FieldSelection::Fields(aspects),
                outputs: Default::default(),
            });
            Ok(())
        };
        let mut fields = group.fields.to_vec();
        if let Some(components) = group.components {
            fields.extend(components.prescribed);
            for &join in components.joins {
                match join {
                    ComponentJoin::Relation(edge) => observe(RecordedRead::Relation {
                        relation: edge.kind().get(),
                    }),
                    ComponentJoin::Link {
                        row,
                        from,
                        to,
                        participates,
                    } => {
                        let mut inputs = vec![from, to];
                        inputs.extend(participates);
                        table(row, &inputs)?;
                    }
                }
            }
        }
        table(S::Input::ENTITY, &fields)
    }
}

impl<P, W> Confined<'_, P, W> {
    /// Record only the owner until disclosure admits the entire group.
    /// Under a field-only memo ceiling, declare `reductions(Total)` to
    /// track membership, order and leaves separately from direct reads.
    pub fn reduction<R: worth_query_decl::WorthReduction>(
        &self,
        at: &worth_query_decl::GroupRef<R::Group>,
    ) -> Result<worth_value::Reduced<R::Summary>, Error>
    where
        P: Declares<worth_query_decl::Reduction, R>,
    {
        use worth_relational::{FieldSelection, RecordedRead};
        let inner = &self.inner;
        inner.call.read(|| {
            let decl = worth_query_decl::lowering::ReductionDecl::of::<R>();
            let owner = at.owner().id();
            // A named reduction supplies its own columns without granting
            // direct reads of the owner or members. The pin checks disclosure.
            if !inner.reads.reductions.contains(&decl) {
                if inner.reads.fields.is_some() {
                    return Err(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::OutsideFootprint {
                            reading: inner.reads.recipe,
                            row: decl.owner.name(),
                            reduction: Some(decl.name),
                        },
                    ));
                }
                inner.admit(decl.row.name())?;
            }
            let pin = inner.snapshot.pinned()?;
            inner.call.evidence.borrow_mut().observe(
                pin,
                RecordedRead::Row {
                    row: owner,
                    aspects: FieldSelection::Fields(Default::default()),
                },
            );
            let result = inner.snapshot.reduction::<R>(at)?;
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
