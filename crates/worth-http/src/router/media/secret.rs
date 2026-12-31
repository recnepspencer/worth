use super::{Data, Payload, Reply, Route};
use crate::router::table::RouteEntry;
use crate::{
    codec::QueryParams,
    framing::{get, Body, Head},
    Error, StepUpChallenge, WorthHttpRouter,
};
use bytes::Bytes;
use http::StatusCode;
use std::sync::Arc;
use worth_query_decl::lowering::SecretSlot;
use worth_query_decl::lowering::{
    decode_admitted, encode_column, Action, Declares, DecodeBudget, Entity, FieldRef, WorthAction,
    WorthEntity,
};
use worth_query_decl::{
    lowering::WritableField, lowering::WritesField, EntityId, EntityRef, WorthProgram,
};
use worth_query_host::{
    self as host, reveal_intent, FreshAuthProof, GrantTarget, IntentDigest, KeyProvider, KmsScope,
    Run, Session,
};
use zeroize::Zeroizing;

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// POST a bounded canonical column to seal, an empty body to rotate
    /// to the provider's active key, or a fresh credential to reveal.
    /// The trusted issuer must bind the proof to the verified event,
    /// retaining its nonce and time across repeated presentations.
    ///
    /// A reveal whose credential the issuer refuses, empty included, or
    /// whose proof is stale, spent or not enough for the row, answers
    /// `401` with the [`StepUpChallenge`] to authenticate for.
    pub fn secret<A, E, S, const I: u16>(
        &mut self,
        path: &'static str,
        target: impl Fn(&QueryParams) -> Result<EntityRef<E>, Error> + Send + Sync + 'static,
        field: FieldRef<E, S, I>,
        custody: (Arc<dyn KeyProvider>, KmsScope),
        authenticate: impl Fn(EntityId, IntentDigest, GrantTarget, &[u8]) -> Option<FreshAuthProof>
            + Send
            + Sync
            + 'static,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow
            + WritesField<E, I>,
        E: WorthEntity + WritableField<I> + 'static,
        S: SecretSlot + 'static,
    {
        let authority = Arc::new(Authority {
            keys: custody.0,
            kms: custody.1,
            issue: Box::new(authenticate),
        });
        self.insert(
            path,
            RouteEntry::Field(Route::Secret(Box::new(move |session, head, params, _| {
                let (op, size) = Operation::parse(head)?;
                let id = target(params)?;
                let authority = authority.clone();
                // One allocation, so growth cannot leave a released copy.
                Ok(Payload::Secret(
                    Zeroizing::new(Vec::with_capacity(size)),
                    Box::new(move |body| {
                        authority.execute::<P, A, E, S, I>(&session, id, field, op, body)
                    }),
                ))
            }))),
        )
    }
}

enum Operation {
    Seal,
    Rotate,
    Reveal,
}

impl Operation {
    fn parse(head: &Head) -> Result<(Self, usize), Error> {
        let Body::Fixed(size) = head.body else {
            return Err(Error::Invalid);
        };
        if !head.post()
            || head.headers.contains_key("if-match")
            || head.headers.contains_key("if-none-match")
        {
            return Err(Error::Invalid);
        }
        let op = match get(&head.headers, "secret-operation")? {
            Some("seal") if size > 0 => Operation::Seal,
            Some("rotate") if size == 0 => Operation::Rotate,
            // An empty reveal asks which step-up it needs.
            Some("reveal") => Operation::Reveal,
            _ => return Err(Error::Invalid),
        };
        Ok((op, size))
    }
}

type Issue =
    dyn Fn(EntityId, IntentDigest, GrantTarget, &[u8]) -> Option<FreshAuthProof> + Send + Sync;

struct Authority {
    keys: Arc<dyn KeyProvider>,
    kms: KmsScope,
    issue: Box<Issue>,
}

impl Authority {
    fn execute<P, A, E, S, const I: u16>(
        &self,
        session: &Session<P>,
        id: EntityRef<E>,
        field: FieldRef<E, S, I>,
        op: Operation,
        body: &[u8],
    ) -> Result<Reply, Error>
    where
        P: Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + worth_query_decl::lowering::WorthRow
            + WritesField<E, I>,
        E: WorthEntity + WritableField<I>,
        S: SecretSlot,
    {
        let Self { keys, kms, issue } = self;
        let custody = (keys.as_ref(), kms);
        match op {
            Operation::Seal => {
                let plain = Zeroizing::new(
                    decode_admitted::<S::Plain>(body, DecodeBudget::STORED)
                        .map_err(|_| Error::Invalid)?,
                );
                crate::router::acted_error(
                    session
                        .act(
                            Run::fresh(id, A::from_slots(&[]).map_err(|_| Error::Invalid)?),
                            |d, _| d.seal(id, field, &plain, custody),
                        )
                        .map_err(|_| Error::Missing)?,
                )?;
            }
            Operation::Rotate => {
                let version = keys.active_version(kms).map_err(|_| Error::Transport)?;
                crate::router::acted_error(
                    session
                        .act(
                            Run::fresh(id, A::from_slots(&[]).map_err(|_| Error::Invalid)?),
                            |d, _| {
                                // Require disclosure before even a no-op rotation
                                // can distinguish a populated slot from absence.
                                d.read_field(id, field)?;
                                d.rotate(id, field, custody, version)
                            },
                        )
                        .map_err(|_| Error::Missing)?,
                )?;
            }
            Operation::Reveal => {
                let (intent, target) = (reveal_intent(id, field), GrantTarget::Entity(id.id()));
                // Asked for before any row is read, so it says nothing of one.
                let step_up = || Error::StepUp(Box::new(StepUpChallenge::new(intent, [target])));
                let proof = issue(session.principal(), intent, target, body).ok_or_else(step_up)?;
                let plain = session
                    .reveal(id, field, &proof, keys.as_ref(), kms)
                    .map_err(|error| {
                        // A row the caller may not reveal refuses alike.
                        if matches!(error, host::Error::StepUpRequired(_)) {
                            step_up()
                        } else {
                            Error::Missing
                        }
                    })?;
                let bytes = encode_column(plain.expose())
                    .map_err(|_| Error::Encoding)?
                    .into_vec();
                return Ok(Reply {
                    status: StatusCode::OK,
                    headers: String::new(),
                    data: Data::Secret(Bytes::from_owner(Zeroizing::new(bytes))),
                });
            }
        }
        Ok(Reply::committed())
    }
}
