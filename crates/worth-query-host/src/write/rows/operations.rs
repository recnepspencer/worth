use super::*;

impl crate::write::DraftCore<'_> {
    pub(in super::super) fn effect_input(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<crate::EffectInput, Error> {
        let layout = self.core.lowered.layout(field.entity.table())?;
        let aspect = layout.aspect_of(field.index)?;
        Ok(self.tx.effect_input(field.entity, aspect, agent, purpose)?)
    }

    pub(in super::super) fn insert<E: WorthEntity>(
        &mut self,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert(row)
    }

    pub(in super::super) fn insert_keyed<E: WorthEntity>(
        &mut self,
        key: &[u8],
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert_keyed(key, row)
    }

    pub(in super::super) fn insert_witnessed<E: WorthEntity>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error> {
        let placement = Placement::Witnessed(key, witnesses);
        self.field_stage().place(row, placement)
    }

    pub(in super::super) fn insert_part<C: worth_query_decl::FamilyPart>(
        &mut self,
        owner: EntityId,
        key: u64,
        slots: Vec<Option<Value>>,
    ) -> Result<EntityRef<C>, Error> {
        let layout = self.core.lowered.layout(C::ENTITY.table())?;
        let key = key.to_le_bytes();
        let placement = Placement::Part(owner, &key);
        let id = self.field_stage().born(layout, slots, None, placement)?;
        Ok(EntityRef::new(id)?)
    }

    pub(in super::super) fn insert_class_child_keyed<E: worth_query_decl::lowering::ClassChild>(
        &mut self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
        slots: Vec<Option<Value>>,
    ) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let id = owner.id();
        if !matches!(layout.class, Some(crate::schema::ClassSide::Child { via, owner })
            if owner == id.table() && slots.get(via) == Some(&Some(Value::Entity(id))))
        {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "the child must name its declared owner",
            ));
        }
        self.visible(id)?;
        let entity =
            self.field_stage()
                .born(layout, slots, None, Placement::KeyedChild(id, key))?;
        Ok(EntityRef::new(entity)?)
    }

    pub(in super::super) fn place_principal<E: WorthPrincipal>(
        &mut self,
        principal: EntityId,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let tx = &mut *self.tx;
        if principal.table() != layout.table
            || !tx.principal_registered(principal)?
            || (tx.exists(principal)? && !tx.field_reader()?.visible(principal)?)
        {
            return Err(Error::NotFound(principal));
        }
        let placement = Placement::Principal(principal);
        self.field_stage().place(row, placement)
    }

    pub(in super::super) fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.field_stage().insert_owned(parent, row)
    }

    pub(in super::super) fn reparent<E: WorthOwned>(
        &mut self,
        id: EntityRef<E>,
        parent: EntityRef<E::Parent>,
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.core.lowered.schema.require_authored(layout.table)?;
        self.move_owned(layout, id.id(), parent.id())
    }

    fn move_owned(
        &mut self,
        layout: &EntityLayout,
        id: EntityId,
        parent: EntityId,
    ) -> Result<(), Error> {
        let old = self.field_stage().parent_of(layout, id)?;
        let (Some(owner), Some(old)) = (layout.owner, old) else {
            return Err(Error::NotFound(id));
        };
        // A parent the writer may not see answers as the row being absent,
        // never naming the parent.
        match self.visible(old) {
            Err(Error::NotFound(_)) => return Err(Error::NotFound(id)),
            seen => seen?,
        }
        if old == parent {
            // Rewriting the edge it holds changes no cell, yet the spine
            // still authorizes the write on the row and its parent, so a
            // writer refused either learns nothing from a move in place.
            self.tx.relate(owner.relation, old, id)?;
            self.log.wrote(layout.name);
            return Ok(());
        }
        let (slots, cold) = self.field_stage().stored_slots(layout, id)?;
        self.tx.unrelate(owner.relation, old, id)?;
        self.tx.relate(owner.relation, parent, id)?;
        let moved = (&slots[..], Some(parent));
        self.field_stage().store(
            (layout, id),
            ((&slots, Some(old)), &cold),
            moved,
            Written::None,
        )
    }

    pub(in super::super) fn put<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        row: E,
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let mut fields = self.field_stage();
        let parent = fields.parent_of(layout, id.id())?;
        let (before, cold) = fields.stored_slots(layout, id.id())?;
        let after = row.into_slots()?;
        let written = Written::All;
        fields.store(
            (layout, id.id()),
            ((&before, parent), &cold),
            (&after, parent),
            written,
        )
    }

    pub(in super::super) fn attach_blob<
        E: WorthEntity,
        F: worth_query_decl::lowering::BlobSlot,
        const I: u16,
    >(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
        staged: crate::StagedBlobId,
    ) -> Result<worth_value::BlobRef, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.visible(id.id())?;
        let aspect = layout.aspect_of(field.index())?;
        let blob = self.tx.resolve_blob(id.id(), aspect, staged)?;
        self.field_stage().write_slot(
            layout,
            (id.id(), field.index()),
            Some(Value::blob(blob)),
            Written::Attachment(field.index(), staged),
        )?;
        Ok(blob)
    }

    pub(in super::super) fn set<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        value: T,
    ) -> Result<(), Error> {
        self.field_stage().set(id, field, value)
    }

    pub(in super::super) fn set_formula<
        E: WorthEntity + WritableField<I>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
        source: &str,
    ) -> Result<(), Error> {
        self.set(id, field, FormulaField::new(source))
    }

    pub(in super::super) fn clear<E: WorthEntity + WritableField<I>, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Option<T>, I>,
    ) -> Result<(), Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        self.field_stage()
            .set_slot(layout, (id.id(), field.index()), None)
    }

    pub(in super::super) fn add<E: WorthEntity + WritableField<I>, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, Counter, I>,
        delta: i64,
    ) -> Result<(), Error> {
        self.visible(id.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let aspect = layout.aspect_of(field.index())?;
        let total = match self.tx.get(id.id(), aspect)?.as_deref() {
            Some([Value::Int(total)]) => *total,
            _ => 0,
        };
        let total = total.checked_add(delta).ok_or(Error::unsupported(
            field.name(),
            "the counter would overflow i64",
        ))?;
        self.tx.put(id.id(), aspect, vec![Value::Int(total)])?;
        self.log
            .fields
            .wrote
            .insert((layout.name, Some(field.index())));
        Ok(())
    }

    pub(in super::super) fn move_scope<E: WorthEntity>(
        &mut self,
        entity: EntityRef<E>,
        scope: ScopeKey,
    ) -> Result<(), Error> {
        self.tx.move_scope(entity.id(), scope)?;
        self.log.wrote(E::ROW_NAME);
        Ok(())
    }

    pub(in super::super) fn delete<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<(), Error> {
        self.field_stage().delete(id)
    }

    pub(in super::super) fn relate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.field_stage().relate::<R>(from, to)
    }

    pub(in super::super) fn unrelate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        self.field_stage().unrelate::<R>(from, to)
    }
}
