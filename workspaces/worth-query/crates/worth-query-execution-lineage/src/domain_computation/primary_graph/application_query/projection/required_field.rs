use super::*;

impl<'row, Schema, Query> WorthQueryApplicationProjectionRow<'row, Schema, Query> {
    /// Reads a payload slot of the relation occurrence that supplies this row.
    pub fn relation_field<Slot, Field>(
        &self,
        selector: ApplicationQueryResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<Field::Value, WorthQueryApplicationProjectionDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RelationSelection,
        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.field(selector)
    }

    pub fn disclosed_field<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<WorthQueryApplicationDisclosed<Value>, WorthQueryApplicationProjectionDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,

        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        let projected = match self.disclosed_required_field(selector)? {
            WorthQueryApplicationDisclosed::Disclosed(projected) => projected,
            WorthQueryApplicationDisclosed::Omitted(omission) => {
                return Ok(WorthQueryApplicationDisclosed::Omitted(omission))
            }
        };
        use worth_query_declaration::facade::application_schema::ApplicationFieldBindingOwnerKind;
        let decode = match selector.source_owner() {
            ApplicationFieldBindingOwnerKind::Entity => self.decode.decode::<Field::Binding>(
                selector.entity(),
                selector.aspect(),
                selector.field(),
                projected.value(),
            ),
            ApplicationFieldBindingOwnerKind::Relation => {
                self.decode.decode_relation::<Field::Binding>(
                    selector.entity(),
                    selector.aspect(),
                    selector.field(),
                    projected.value(),
                )
            }
        };
        let value = decode.ok_or_else(|| {
            projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldTypeMismatch,
                projected.result_path(),
            )
        })?;
        Ok(WorthQueryApplicationDisclosed::Disclosed(value))
    }

    fn disclosed_required_field<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<
        WorthQueryApplicationDisclosed<&super::WorthQueryApplicationProjectedField>,
        WorthQueryApplicationProjectionDenial,
    >
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,

        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        let projected = self.node.field(selector.slot_type());
        let requested;
        let slot = if let Some(actual) = projected.filter(|actual| actual.matches(&selector)) {
            actual.slot_key_identity().as_ref()
        } else {
            requested = selector.slot_key();
            &requested
        };
        if let Some(omission) = self.omission(slot) {
            return Ok(WorthQueryApplicationDisclosed::Omitted(omission));
        }
        if !self.governance.is_disclosed(slot) {
            return Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldContractMismatch,
                selector.slot_type(),
            ));
        }
        let projected = self.node.field(selector.slot_type()).ok_or_else(|| {
            projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldNotProjected,
                selector.slot_type(),
            )
        })?;
        if !projected.matches(&selector) {
            return Err(projection_denial(
                WorthQueryApplicationProjectionDenialKind::FieldContractMismatch,
                projected.result_path(),
            ));
        }
        Ok(WorthQueryApplicationDisclosed::Disclosed(projected))
    }
    pub fn required_field<Slot, Entity, Aspect, Field, Value>(
        &self,
        selector: ApplicationQueryResultFieldRef<Query, Slot, Schema, Field>,
    ) -> Result<&super::WorthQueryApplicationProjectedField, WorthQueryApplicationProjectionDenial>
    where
        Field: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
            Entity = Entity,
            Aspect = Aspect,
            Value = Value,
        >,
        Field::Binding: ApplicationReadableScalarValueBinding,

        Query: ApplicationQueryMarkerIdentity<Schema>,
        Slot: WorthQueryPortableType,
    {
        self.disclosed_required_field(selector)?
            .into_required(WorthQueryApplicationProjectionDenialKind::FieldOmitted)
    }
}
