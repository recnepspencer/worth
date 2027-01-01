use super::Error;
use worth_query_decl::lowering::{
    disclosed_slot, ComponentRef, Disclosed, EntityDecl, FieldRef, FieldType, GroupRef,
    SettledProducer, SubjectRef, WorthComponents, WorthEntity, WorthReduction, WorthRow,
    WorthSubject,
};
use worth_query_decl::EntityRef;

impl super::confined::ConfinedCore<'_> {
    /// Resolve the disclosed component, including dependencies on a miss.
    pub(in crate::read) fn component_of<C: WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<ComponentRef<C>>, Error> {
        let inner = self;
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
}

impl super::ConfinedCore<'_> {
    pub(in crate::read) fn field<E: WorthEntity, T: FieldType, const I: u16>(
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

    pub(in crate::read) fn output<P, Pr: SettledProducer>(
        &self,
        subject: impl SubjectRef<P, Subject = Pr::Subject>,
    ) -> Result<Option<Pr::Output>, Error> {
        self.call.read(|| {
            self.admit_fields(<Pr::Subject as WorthSubject>::Input::ROW_NAME, &[])?;
            let (id, group) = subject.subject()?;
            let pinned = self.snapshot.pinned()?;
            let (table, aspect) = pinned.core.lowered.output(Pr::PRODUCER.name())?;
            if group.is_some() {
                if !self.reads.outputs.contains(&Pr::PRODUCER.name()) {
                    return Err(self.outside(Pr::PRODUCER.name()));
                }
                self.observe_row(
                    id,
                    worth_relational::FieldSelection::Fields(Default::default()),
                );
                self.membership::<Pr::Subject>()?;
            }
            self.snapshot.output::<Pr>(id, group, |row| {
                if table == row.table() {
                    self.record_aspect(row, aspect);
                    self.call.evidence.borrow_mut().observe(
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

    /// Changes to an address or its label can move a read to a different
    /// incarnation without touching the old output. Membership inputs are
    /// open by construction and consist only of the via, keys and joins.
    fn membership<S: WorthSubject>(&self) -> Result<(), Error> {
        use worth_query_decl::lowering::ComponentJoin;
        use worth_relational::{FieldSelection, RecordedRead};
        let pin = self.snapshot.pinned()?;
        let Some(group) = S::GROUP else { return Ok(()) };
        let observe = |read| self.call.evidence.borrow_mut().observe(pin, read);
        let table = |row: EntityDecl, fields: &[u16]| -> Result<(), Error> {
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

    pub(in crate::read) fn reduction<R: WorthReduction>(
        &self,
        at: &GroupRef<R::Group>,
    ) -> Result<worth_value::Whole<R::Summary>, Error> {
        use worth_relational::{FieldSelection, RecordedRead};
        self.call.read(|| {
            let decl = worth_query_decl::lowering::ReductionDecl::of::<R>();
            let owner = at.owner().id();
            if !self.reads.reductions.contains(&decl) {
                if self.reads.fields.is_some() {
                    return Err(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::OutsideFootprint {
                            reading: self.reads.recipe,
                            row: decl.owner.name(),
                            reduction: Some(decl.name),
                        },
                    ));
                }
                self.admit(decl.row.name())?;
            }
            let pin = self.snapshot.pinned()?;
            self.call.evidence.borrow_mut().observe(
                pin,
                RecordedRead::Row {
                    row: owner,
                    aspects: FieldSelection::Fields(Default::default()),
                },
            );
            let result = self.snapshot.reduction::<R>(at)?;
            if !decl.co_disclosed() {
                let (_, aspect) = pin.core.reduction_slot::<R>()?;
                let values = worth_query_decl::lowering::GroupKey::values(at.key())?;
                self.call.evidence.borrow_mut().observe(
                    pin,
                    RecordedRead::Group {
                        table: decl.row.table(),
                        aspect,
                        owner,
                        key: worth_value::encode_column(&values)?.into_vec(),
                    },
                );
            } else if matches!(&result, worth_value::Whole::Known(_)) {
                let table = decl.row.table();
                let layout = pin.core.lowered.layout(table)?;
                let columns = std::iter::once(&decl.via)
                    .chain(decl.keys)
                    .chain(decl.order)
                    .chain(decl.leaf)
                    .map(|&i| layout.aspect_of(usize::from(i)))
                    .collect::<Result<_, _>>()?;
                self.call.evidence.borrow_mut().observe(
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
