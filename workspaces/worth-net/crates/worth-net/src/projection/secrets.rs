use std::sync::Arc;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use worth_query_decl::facade::application_schema::{
    fragment::{RecordSelection, SecretFieldValueBinding},
    ApplicationBindingContext, SecretDigest, SecretField,
};
use worth_query_host::{
    facade::{eligibility::WorthQueryEligibilityQuestion, SecretRevealDenial},
    InstallableProgram, Session,
};
use zeroize::Zeroize;

use super::{source::canonical_row, ProjectionRoute};
use crate::wire::FrameEncodingDenied;

#[derive(Deserialize, Serialize)]
pub struct ProjectionSecretRow<Public, T> {
    pub public: Public,
    pub secret: ProjectionSecret<T>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ProjectionSecret<T> {
    Unset,
    Digest(SecretDigest),
    Plaintext(T),
}

pub(super) type SecretRowEncoder<P, R> =
    Arc<dyn Fn(&Session<'_, P>, &R, usize) -> Result<Vec<u8>, FrameEncodingDenied> + Send + Sync>;

impl<P: InstallableProgram, Q, Admission, Row: 'static> ProjectionRoute<P, Q, Admission, Row> {
    /// Encode one installed secret column. The Query session must admit both
    /// the entity and its independent ReadSecret ability before this route can
    /// serialize plaintext.
    pub fn with_secret_field<Context, Ability, Key, Column, Public, T>(
        mut self,
        key: fn(&Row) -> WorthQueryEligibilityQuestion<P::Schema, Context, Ability, Key>,
        column: Column,
        select: for<'row> fn(&'row Row) -> (Public, Option<&'row SecretField<T>>),
    ) -> Self
    where
        Context: ApplicationBindingContext<P::Schema> + 'static,
        Ability: 'static,
        Key: RecordSelection + 'static,
        Key::Value: Clone,
        Column: RecordSelection<
                Entity = Key::Entity,
                Value = SecretField<T>,
                Binding = SecretFieldValueBinding<T>,
            > + Copy
            + Send
            + Sync
            + 'static,
        Public: Serialize + 'static,
        T: DeserializeOwned + Serialize + Zeroize + 'static,
    {
        let permits_reveal = self.policy.allow_authorized_secret_reveal;
        self.secret_encoder = Some(Arc::new(move |session, row, budget| {
            let (public, field) = select(row);
            let Some(field) = field else {
                return canonical_row(
                    &ProjectionSecretRow {
                        public,
                        secret: ProjectionSecret::<&T>::Unset,
                    },
                    budget,
                );
            };
            let revealed = if permits_reveal {
                match session.secrets().reveal_field(&key(row), column) {
                    Ok(revealed) => Some(revealed),
                    Err(SecretRevealDenial::AccessDenied) => None,
                    Err(_) => return Err(FrameEncodingDenied),
                }
            } else {
                None
            };
            let secret = revealed.as_ref().map_or_else(
                || ProjectionSecret::Digest(field.summary().digest),
                |revealed| ProjectionSecret::Plaintext(revealed.expose()),
            );
            canonical_row(&ProjectionSecretRow { public, secret }, budget)
        }));
        self
    }
}
