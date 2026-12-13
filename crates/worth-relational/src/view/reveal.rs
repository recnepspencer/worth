//! Revealing one sealed secret field: only with the `Reveal` ability on the
//! row, fenced like every other read, and bound to exactly the home,
//! entity, aspect, field and KMS scope it was sealed under.

use std::sync::Arc;

use worth_authz::{Ability, DisclosedField, FreshAuthRefusal, GrantTarget, IntentDigest};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{
    reveal_secret, KeyProvider, KmsScope, RevealedSecret, SecretBinding, SecretEnvelope,
    WorthBinaryValue,
};
use zeroize::Zeroize;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::{Error, FreshAuthSpend};

/// Which secret field to reveal, and the binding it was sealed under. Its
/// names are what a step-up for it is issued for
/// ([`IntentDigest::of_reveal`]); an envelope of another field does not
/// open under them.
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
/// [`ReadView::authorize_reveal`] makes one, from the witness that the
/// caller's own commit spent a step-up for exactly this reveal.
pub struct RevealAuthorization<'v, 'a> {
    view: &'v ReadView,
    request: RevealRequest<'a>,
}

impl ReadView {
    /// Leave for this view's principal to reveal `request`, taking the one
    /// `spend` of a single-use step-up issued for that very reveal. Refused
    /// when the step-up was issued to anyone else or for anything else, is
    /// stale at the view's instant, or is not shown spent here.
    pub fn authorize_reveal<'v, 'a>(
        &'v self,
        request: RevealRequest<'a>,
        spend: FreshAuthSpend,
    ) -> Result<RevealAuthorization<'v, 'a>, Error> {
        let intent =
            IntentDigest::of_reveal(request.entity, request.aspect_name, request.field_name);
        let (key, landed) = spend
            .redeem(self.audience.principal(), intent, self.audience.at())
            .map_err(worth_authz::Error::from)?;
        let row = self.root.home_rows.get(&key)?;
        if row.is_none_or(|row| row.stamp() != landed) {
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
