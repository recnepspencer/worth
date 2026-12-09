//! Revealing one sealed secret field: only with the `Reveal` ability on the
//! row, fenced like every other read, and bound to exactly the home,
//! entity, aspect, field and KMS scope it was sealed under.

use worth_authz::{Ability, DisclosedField, GrantTarget, RowRef};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{reveal_secret, KeyProvider, KmsScope, RevealedSecret, SecretBinding};

use super::ReadView;
use crate::constraints::aspect_key;
use crate::Error;

/// Which secret field to reveal, and the binding it was sealed under.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct RevealRequest<'a> {
    pub entity: EntityId,
    pub aspect: SchemaAspectId,
    pub field: usize,
    pub aspect_name: &'a str,
    pub field_name: &'a str,
    pub kms: &'a KmsScope,
}

impl ReadView {
    /// The plaintext of a sealed text field.
    pub fn reveal_field(
        &self,
        request: &RevealRequest<'_>,
        provider: &dyn KeyProvider,
    ) -> Result<RevealedSecret<String>, Error> {
        let placement = self
            .placement(request.entity)?
            .ok_or(Error::UnknownEntity(request.entity))?;
        let row = self
            .rows()
            .get(&aspect_key(placement, request.entity, request.aspect))?
            .ok_or(Error::UnknownEntity(request.entity))?;
        let shape = self.shape(request.aspect)?;
        let reference = RowRef::new(request.entity, placement.scope);
        let disclosed =
            self.disclose(|disclosure| Ok(disclosure.project(reference, &shape, row.cell())?))?;
        let Some(DisclosedField::Revealable(envelope)) = disclosed
            .as_ref()
            .and_then(|row| row.field(request.field))
            .cloned()
        else {
            return Err(Error::Authz(worth_authz::Error::MissingRight {
                principal: self.audience.principal(),
                ability: Ability::Reveal,
                target: GrantTarget::Entity(request.entity),
            }));
        };
        let binding = SecretBinding {
            home: self.root.home,
            entity: request.entity,
            aspect: request.aspect_name,
            field: request.field_name,
            scope: request.kms,
        };
        Ok(reveal_secret(provider, binding, &envelope)?)
    }
}
