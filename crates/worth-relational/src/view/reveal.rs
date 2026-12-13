//! Revealing one sealed secret field: only with the `Reveal` ability on the
//! row, fenced like every other read, and bound to exactly the home,
//! entity, aspect, field and KMS scope it was sealed under.

use std::sync::Arc;

use worth_authz::{
    Ability, DisclosedField, FreshAuthAdmission, FreshAuthRefusal, GrantTarget, IntentDigest,
};
use worth_id::{EntityId, SchemaAspectId, Stamp};
use worth_value::{
    reveal_secret, KeyProvider, KmsScope, RevealedSecret, SecretBinding, SecretEnvelope,
    WorthBinaryValue,
};
use zeroize::Zeroize;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::constraints::nonce_key;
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

/// Leave to reveal one field once. Only
/// [`ReadView::authorize_reveal`] makes one, from a step-up proof the
/// caller's own commit spent.
pub struct RevealAuthorization<'v, 'a> {
    view: &'v ReadView,
    request: RevealRequest<'a>,
}

impl ReadView {
    /// Leave for this view's principal to reveal `request`, for which the
    /// single-use `admission` was issued as `intent` and spent by the
    /// commit published at `spent`.
    pub fn authorize_reveal<'v, 'a>(
        &'v self,
        request: RevealRequest<'a>,
        (admission, intent): (FreshAuthAdmission, IntentDigest),
        spent: Stamp,
    ) -> Result<RevealAuthorization<'v, 'a>, Error> {
        let principal = self.audience.principal();
        admission.deadline(principal, intent)?;
        let key = admission.spends().map(|nonce| nonce_key(principal, nonce));
        let row = key.map(|key| self.root.home_rows.get(&key)).transpose()?;
        if row.flatten().is_none_or(|row| row.stamp() != spent) {
            return Err(worth_authz::Error::from(FreshAuthRefusal::NotSpent).into());
        }
        Ok(RevealAuthorization {
            view: self,
            request,
        })
    }

    /// The plaintext of a sealed field, decoded as the type it was sealed
    /// as; a plaintext of another type refuses as tampered.
    pub fn reveal_field<T: WorthBinaryValue + Zeroize>(
        RevealAuthorization { view, request }: RevealAuthorization<'_, '_>,
        provider: &dyn KeyProvider,
    ) -> Result<RevealedSecret<T>, Error> {
        let branch = view.branch;
        if !view.root.reference(branch)?.is_live() {
            return Err(Error::EffectPosture { branch });
        }
        let (binding, envelope) = view.revealable(&request)?;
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
