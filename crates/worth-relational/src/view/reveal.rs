//! Revealing one sealed secret field: only with the `Reveal` ability on the
//! row, fenced like every other read, and bound to exactly the home,
//! entity, aspect, field and KMS scope it was sealed under.

use std::sync::Arc;

use worth_authz::{Ability, DisclosedField, GrantTarget};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{
    reveal_secret, KeyProvider, KmsScope, RevealedSecret, SecretBinding, SecretEnvelope,
    WorthBinaryValue,
};
use zeroize::Zeroize;

use super::lookup::DisclosedLookup;
use super::ReadView;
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
    /// The plaintext of a sealed field, decoded as the type it was sealed
    /// as; a plaintext of another type refuses as tampered.
    pub fn reveal_field<T: WorthBinaryValue + Zeroize>(
        &self,
        request: &RevealRequest<'_>,
        provider: &dyn KeyProvider,
    ) -> Result<RevealedSecret<T>, Error> {
        if !self.root.reference(self.branch)?.is_live() {
            return Err(Error::EffectPosture {
                branch: self.branch,
            });
        }
        let (binding, envelope) = self.revealable(request)?;
        Ok(reveal_secret(provider, binding, &envelope)?)
    }

    /// The envelope `request` names and the binding it was sealed under,
    /// refused alike when it is absent, withheld or unrevealable.
    fn revealable<'r>(
        &self,
        request: &RevealRequest<'r>,
    ) -> Result<(SecretBinding<'r>, Arc<SecretEnvelope>), Error> {
        let shape = self.shape(request.aspect)?;
        // Absent, withheld and unrevealable refuse alike, so a refusal
        // never tells whether the entity or its row exists.
        let disclosed = self.disclose(|disclosure| {
            let entity = (request.entity, request.aspect);
            Ok(match self.projected(entity, &shape, disclosure)? {
                DisclosedLookup::Visible(row) => Some(row),
                DisclosedLookup::Hidden => None,
            })
        })?;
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
        Ok((binding, envelope))
    }
}
