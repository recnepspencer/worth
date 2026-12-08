use super::*;
use worth_foundational::facade::SecretCustodyDenial;
use worth_relational::facade::transactions::PendingSecretField;

impl<S, O, I, Scope> WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope> {
    #[doc(hidden)]
    pub fn write_secret_candidate<E>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        field: ColumnIdentity,
        pending: PendingSecretField,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.native_effects()
            .write_field_with(target.borrowed(), field, |entity, locator| {
                pending.seal(entity, locator).map_err(|cause| {
                    let kind = match cause {
                        SecretCustodyDenial::KmsUnavailable(_) => {
                            WorthQueryApplicationAttemptDenialKind::KmsUnavailable
                        }
                        _ => WorthQueryApplicationAttemptDenialKind::InvalidEffectValue,
                    };
                    denial(kind, field.field())
                })
            })
    }

    #[doc(hidden)]
    pub fn initialize_secret_candidate<E>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<S, E>,
        field: ColumnIdentity,
        pending: PendingSecretField,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.native_effects()
            .initialize_secret(target.borrowed(), field, pending)
    }
}

impl EffectCore<'_> {
    fn initialize_secret(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        pending: PendingSecretField,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.reserve_effects(0)?;
        self.validate_target(target, field.entity())?;
        let locus = field.locus();
        admit_initial_field(self.contracts, self.operation, &locus)?;
        let locator = self.field_locator(field.entity(), field.aspect(), field.field())?;
        let foreign = || {
            denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.entity(),
            )
        };
        let created = target.created_effect.ok_or_else(foreign)?;
        let Some(WorthQueryApplicationRealizedEffect::CreateEntity {
            fields,
            secret_fields,
            ..
        }) = self.effects.get(created)
        else {
            return Err(foreign());
        };
        let occupied = fields
            .keys()
            .chain(secret_fields.iter().flat_map(|pending| pending.keys()));
        self.require_exclusive_initialization(target, &locator, occupied)?;
        let presence = self.layout.record_presence_locator(&locus).cloned();
        self.revise_effect(created);
        let WorthQueryApplicationRealizedEffect::CreateEntity {
            fields,
            secret_fields,
            ..
        } = &mut self.effects[created]
        else {
            unreachable!("validated effect must remain the creation");
        };
        secret_fields
            .get_or_insert_with(Default::default)
            .insert(locator, pending);
        if let Some(presence) = presence {
            fields.insert(presence, AspectValue::Bool(true));
        }
        Ok(())
    }
}
