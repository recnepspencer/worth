use super::{
    check_written, AspectWrite, EditStageCore, EntityId, EntityLayout, Error, FieldWrites,
    HomeReferences, RowState, SchemaAspectId, StagedBlobId, Value, Written,
};

pub(in crate::write) enum Placement<'k> {
    Scoped,
    Owner,
    Child(EntityId),
    KeyedChild(EntityId, &'k [u8]),
    Principal(EntityId),
    Witnessed(&'k [u8], &'k [EntityId]),
    Part(EntityId, &'k [u8]),
    ByKey(&'k [u8]),
}

pub(super) struct Prepared {
    written: Written,
    cells: Vec<AspectWrite>,
    references: HomeReferences,
    attachment: Option<(SchemaAspectId, StagedBlobId)>,
}

impl crate::write::EditStageCore<'_> {
    /// Writes `entity` from the stored `before` row to `after`, naming the
    /// fields `written`: only the aspects whose value moved. A written `cold`
    /// field, left unread, is compared as stored, never by its bytes.
    pub(in crate::write) fn store(
        &mut self,
        (layout, entity): (&EntityLayout, EntityId),
        (before, cold): (RowState<'_>, &[usize]),
        after: RowState<'_>,
        written: Written,
    ) -> Result<(), Error> {
        let mut kept = std::borrow::Cow::Borrowed(before.0);
        let mut moved = Vec::new();
        for &index in cold.iter().filter(|index| written.contains(**index)) {
            let slot = layout.slot(index)?;
            let value = after.0.get(index).cloned().flatten();
            let cell = value.as_ref().map(|v| slot.cell(v));
            let cell = cell.transpose()?.unwrap_or_default();
            if self.tx.holds(entity, slot.aspect(), cell)? {
                if let Some(kept) = kept.to_mut().get_mut(index) {
                    *kept = value;
                }
            } else {
                moved.push(index);
            }
        }
        let before = (&kept[..], before.1);
        let prepared = self.prepare((layout, Some(entity)), before, after, (written, &moved))?;
        self.apply(layout, entity, prepared, false)
    }

    pub(super) fn prepare(
        &mut self,
        (layout, entity): (&EntityLayout, Option<EntityId>),
        before: RowState<'_>,
        after: RowState<'_>,
        (written, moved): (Written, &[usize]),
    ) -> Result<Prepared, Error> {
        self.core
            .lowered
            .schema()
            .require_authored(layout.table())?;
        if self
            .core
            .program
            .entity(layout.name())
            .is_some_and(|e| e.answers().is_some())
        {
            return Err(Error::unsupported(
                layout.name(),
                "only Draft::request_answer and Draft::answer write an answer",
            ));
        }
        if entity.is_some() {
            let is_transition = self.active_action.is_none();
            for (index, field) in layout.fields().iter().enumerate() {
                if !written.contains(index) {
                    continue;
                }
                if field.is_address() {
                    return Err(Error::unsupported(
                        field.name(),
                        "cannot change a permanent key field",
                    ));
                }
                let writers = field.written_by_actions();
                if writers.is_empty() {
                    continue;
                }
                let writer_authorized = self
                    .active_action
                    .is_some_and(|name| writers.contains(&name));
                if !worth_query_runtime::admit_slot_write(
                    is_transition,
                    true,
                    writer_authorized,
                    field.has_initial(),
                    false,
                    false,
                ) {
                    return Err(Error::from(crate::WriteViolation {
                        action: self.active_action.unwrap_or("transition"),
                        entity: layout.name(),
                        field: Some(field.name()),
                        verb: crate::EditVerb::Set,
                        reason: crate::WriteReason::Guarded,
                    }));
                }
            }
        }
        // Whether the writer wrote `field` of the row in this attempt, or
        // may read it as the row began, decided through the transaction's
        // disclosure gate.
        let created = entity.is_some_and(|entity| self.created(entity));
        let EditStageCore {
            tx,
            core,
            log,
            prior,
            ..
        } = self;
        let disclosed = |tx: &mut FieldWrites<'_>, field: usize| -> Result<bool, Error> {
            let Some(entity) = entity else {
                return Ok(true);
            };
            Ok(created
                || log.formulas.contains(&(entity, field))
                || prior.is_some_and(|log| log.formulas.contains(&(entity, field)))
                || (tx.disclosed_aspects(entity, &[layout.aspect_of(field)?])?)
                    .is_some_and(|allowed| allowed.iter().all(|&seen| seen)))
        };
        // A withheld link must give the same refusal for an empty field and
        // a hidden endpoint. Check the field before consulting either target.
        if let Some(source) = entity {
            for (index, field) in layout.fields().iter().enumerate() {
                if written.contains(index)
                    && field.linked_relation().is_some()
                    && !disclosed(tx, index)?
                {
                    return Err(Error::not_found_entity(source));
                }
            }
        }
        for (index, field) in layout.fields().iter().enumerate() {
            let Some((_, _, within)) = field.pick() else {
                continue;
            };
            if !written.contains(index) && !within.is_some_and(|slot| written.contains(slot)) {
                continue;
            }
            if entity.is_some() && !disclosed(tx, index)? {
                return Err(Error::unsupported(
                    layout.name(),
                    "unavailable persistent pick",
                ));
            }
            let Some(Some(Value::Name(name))) = after.0.get(index) else {
                continue;
            };
            let via = within.or_else(|| layout.class_parent().map(|(via, _)| via));
            let owner = match via {
                Some(slot) => match after.0.get(slot) {
                    Some(Some(Value::Entity(id))) => Some(*id),
                    _ => None,
                },
                None => entity,
            };
            let Some(owner) = owner else {
                return Err(Error::unsupported(layout.name(), "missing pick owner"));
            };
            let scheme = core.lowered.pick_scheme(field)?;
            if !tx.admits_pick(**name, scheme, owner)? {
                return Err(Error::unsupported(
                    layout.name(),
                    "unavailable persistent pick",
                ));
            }
        }
        // A stored child row names its owner; creating one names it first.
        if let Some((via, _)) = layout.class_parent()
            && matches!(before.0.get(via), Some(Some(_)))
            && before.0.get(via) != after.0.get(via)
        {
            return Err(Error::unsupported(
                layout.name(),
                "a row disclosed with an owner keeps the owner it was created under",
            ));
        }
        let attachment = written.staged(layout)?;
        if attachment.is_none() {
            for (index, slot) in after.0.iter().enumerate() {
                if written.contains(index)
                    && let Some(blob) = slot.as_ref().and_then(Value::held_blob)
                {
                    // Check disclosure first. Matching a withheld value must
                    // have exactly the same outcome as guessing it wrong.
                    let unchanged_slot = disclosed(tx, index)? && before.0.get(index) == Some(slot);
                    if !unchanged_slot {
                        tx.check_blob_field(entity, layout.aspect_of(index)?, *blob)?;
                    }
                }
            }
        }
        check_written::<Error>(&core.program, layout, (after.0, written), &mut |field| {
            if !disclosed(tx, field)? {
                return Ok(None);
            }
            let unread = match (after.0.get(field), entity) {
                (Some(None), Some(entity)) => {
                    let slot = layout.slot(field)?;
                    slot.value(&tx.get(entity, slot.aspect())?.unwrap_or_default())?
                }
                (stored, _) => stored.cloned().flatten(),
            };
            Ok(Some(match unread {
                Some(Value::Text(source)) => Some(source),
                _ => None,
            }))
        })?;
        for (index, field) in layout.fields().iter().enumerate() {
            if !written.contains(index) {
                continue;
            }
            let link = field.linked_relation().is_some();
            if link && let Some(Some(Value::Entity(target))) = before.0.get(index) {
                self.visible(*target)?;
            }
            // A producer must never distinguish a guessed hidden target from
            // an unborn one. Weak references may still outlive their targets.
            if let Some(Some(Value::Entity(target))) = after.0.get(index)
                && (link || self.core.program.producer_weak_ref(layout.name(), index))
            {
                self.visible(*target)?;
            }
        }
        Ok(Prepared {
            written,
            attachment,
            references: self.prepare_references(before.0, after.0)?,
            cells: layout
                .writes(before, after, moved, written)
                .map_err(|error| {
                    if let worth_query_settle::SettleError::DerivedWrite { row, field } = error {
                        Error::from(crate::WriteViolation {
                            action: self.active_action.unwrap_or("transition"),
                            entity: row,
                            field: Some(field),
                            verb: if entity.is_some() {
                                crate::EditVerb::Set
                            } else {
                                crate::EditVerb::Insert
                            },
                            reason: crate::WriteReason::Derived,
                        })
                    } else {
                        Error::from(error)
                    }
                })?,
        })
    }

    pub(super) fn apply(
        &mut self,
        layout: &EntityLayout,
        entity: EntityId,
        Prepared {
            written,
            attachment,
            references,
            cells,
        }: Prepared,
        born: bool,
    ) -> Result<(), Error> {
        self.reference_homes(entity, references)?;
        for (aspect, cell) in cells {
            if attachment.is_some_and(|(target, _)| target == aspect) {
                continue;
            }
            match cell {
                Some(cell) => self.tx.put(entity, aspect, cell)?,
                None if self.tx.get(entity, aspect)?.is_some() => self.tx.remove(entity, aspect)?,
                None => {}
            }
        }
        if let Some((aspect, staged)) = attachment {
            self.tx.bind_blob(entity, aspect, staged)?;
        }
        // Only a write that landed makes its formulas the writer's own.
        let formula = |field: &usize| {
            layout
                .fields()
                .get(*field)
                .is_some_and(|f| f.formula().is_some())
        };
        let named = (0..layout.fields().len()).filter(|f| written.contains(*f) && formula(f));
        self.log.formulas.extend(named.map(|field| (entity, field)));
        self.log.wrote.insert(super::super::SlotWrite {
            verb: if born {
                worth_query_decl::lowering::EditVerb::Insert
            } else if written.slot().is_some() {
                worth_query_decl::lowering::EditVerb::Set
            } else {
                worth_query_decl::lowering::EditVerb::Other
            },
            row: layout.name(),
            slot: written.slot(),
            writer: self.active_action,
            born,
            matches_initial: false,
        });
        Ok(())
    }
}
