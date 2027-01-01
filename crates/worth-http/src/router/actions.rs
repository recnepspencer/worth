//! Each declaration selects its run constructor at expansion time. Quorum
//! requests carry their own proposal inputs, never a server-side plan id.
use super::{
    codec, table, Action, ActionShape, Methods, MountedAction, Representation, RouteEntry,
    WorthHttpRouter, Write,
};
use crate::{wire, Error, StepUpChallenge, WireOutput};
use serde_json::{json, Value};
use worth_id::Domain;
use worth_query_decl::{
    lowering::{Action as Declared, Approves, Declares, Derivation, Latest, Reviewed, WorthAction},
    EntityId, WorthProgram,
};
use worth_query_host::{FreshAuthProof, GrantTarget, InstalledAction, IntentDigest, Plan, Session};

/// Selected by worth_program! from the action's own declaration.
#[doc(hidden)]
pub struct ActionRoute<const REVIEWED: bool, const QUORUM: bool>;

impl ActionRoute<false, false> {
    pub fn mount<P, A>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Declared, A>,
        A: InstalledAction<P, Basis = Latest>,
        A::Made: WireOutput,
        Error: From<A::Refusal>,
    {
        router.action::<A>(path)
    }
}

impl ActionRoute<true, false> {
    pub fn mount<P, A>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Declared, A>,
        A: InstalledAction<P, Basis = Reviewed>,
        A::Made: WireOutput,
        Error: From<A::Refusal>,
    {
        router.mount::<A>(
            path,
            Box::new(|router, session, action, shape| {
                if action.expected.is_none() {
                    return Err(Error::ReviewRequired);
                }
                let input = codec::decode_action::<A>(&action.input)?;
                let subject = input.subject(session.principal()).into();

                let head = session.review_position()?;
                let run = session
                    .plan((&head, input))
                    .map_err(worth_query_host::Error::from)?;
                router.execute(session, action, shape, subject, run)
            }),
        )
    }
}

impl ActionRoute<false, true> {
    pub fn mount<P, A>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Declared, A>,
        A: InstalledAction<P, Basis = Latest> + Approves,
        A::Made: WireOutput,
        Error: From<A::Refusal>,
    {
        router.mount::<A>(
            path,
            Box::new(|router, session, action, shape| {
                let (_, verb) = action.path.rsplit_once('/').ok_or(Error::Missing)?;
                let payload = if verb == "plan" {
                    &action.input
                } else {
                    action.input.get("payload").ok_or(Error::Invalid)?
                };
                let input = codec::decode_action::<A>(payload)?;
                let plan = if verb == "execute"
                    && let Some(key) = action.key(session.principal())?
                {
                    let digest: worth_query_host::ApprovalDigest = action
                        .input
                        .get("digest")
                        .and_then(Value::as_str)
                        .ok_or(Error::Precondition)?
                        .parse()
                        .map_err(|_| Error::Precondition)?;
                    let subject = input.subject(session.principal()).into();
                    session.plan((
                        (
                            digest,
                            WorthHttpRouter::<P>::context::<A>(&action, subject)?,
                        ),
                        key,
                        input,
                    ))
                } else {
                    session.plan(input)
                }
                .map_err(worth_query_host::Error::from)?;
                let digest = plan.digest().to_string();
                if verb == "plan" {
                    return Ok(
                        json!({"digest":digest,"review":codec::encode_row(plan.review()?)?}),
                    );
                }
                if action.input.get("digest").and_then(Value::as_str) != Some(&digest) {
                    return Err(Error::Precondition);
                }
                if verb == "approve" {
                    let vote = session.branches().approve(plan.proposal()?)?;
                    let outcome = match vote.outcome() {
                        worth_query_host::ApprovalOutcome::Recorded => "Recorded",
                        worth_query_host::ApprovalOutcome::Counted => "Counted",
                        worth_query_host::ApprovalOutcome::AlreadyCounted => "AlreadyCounted",
                        worth_query_host::ApprovalOutcome::Discarded(_) => {
                            return Err(Error::Missing)
                        }
                    };
                    return Ok(json!({"digest":digest,"outcome":outcome}));
                }
                let subject = plan.subject().into();
                router.execute(session, action, shape, subject, plan)
            }),
        )
    }
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// Verify a Worth-Proof credential with the service's trusted issuer.
    /// The host independently checks audience, intent, age, coverage and spend.
    pub fn step_up(
        &mut self,
        issue: impl Fn(EntityId, &StepUpChallenge, &str) -> Option<FreshAuthProof>
            + Send
            + Sync
            + 'static,
    ) {
        self.issue = Some(Box::new(issue));
    }

    pub fn action<A: InstalledAction<P, Basis = Latest>>(
        &mut self,
        path: &'static str,
    ) -> Result<(), Error>
    where
        P: Declares<Declared, A>,
        A::Made: WireOutput,
        Error: From<A::Refusal>,
    {
        if A::ACTION.approval_rule().is_some() {
            return Err(Error::Configuration);
        }
        self.mount::<A>(
            path,
            Box::new(|router, session, action, shape| {
                let input = codec::decode_action::<A>(&action.input)?;
                let subject = input.subject(session.principal()).into();

                router.execute(
                    session,
                    action,
                    shape,
                    subject,
                    session.plan(input).map_err(worth_query_host::Error::from)?,
                )
            }),
        )
    }

    fn mount<A: InstalledAction<P>>(
        &mut self,
        path: &'static str,
        write: Box<Write<P>>,
    ) -> Result<(), Error>
    where
        A::Made: WireOutput,
    {
        let shape = ActionShape::of::<A, A::Made>()?;
        let action = MountedAction { shape, write };
        self.insert(path, RouteEntry::Json(Methods::post(action)))
    }

    fn authenticate<A: WorthAction>(
        &self,
        session: &Session<P>,
        action: &Action,
        subject: EntityId,
        intent: IntentDigest,
    ) -> Result<Option<FreshAuthProof>, Error> {
        if A::ACTION.fresh_auth_policy().is_none() {
            return Ok(None);
        }
        let challenge = StepUpChallenge::new(intent, [GrantTarget::Entity(subject)]);
        let proof = self
            .issue
            .as_ref()
            .zip(action.credential.as_deref())
            .and_then(|(issue, credential)| issue(session.principal(), &challenge, credential))
            .filter(|proof| proof.intent() == intent);
        proof
            .map(Some)
            .ok_or_else(|| Error::StepUp(Box::new(challenge)))
    }

    fn context<A: WorthAction>(action: &Action, subject: EntityId) -> Result<[u8; 32], Error> {
        Ok(Derivation::new(Domain::HttpRequest)
            .framed(action.path.as_bytes())
            .framed(A::ACTION.name().as_bytes())
            .fixed(&subject.to_le_bytes())
            .framed(&wire::canonical(&action.input)?)
            .framed(action.expected.as_deref().unwrap_or_default().as_bytes())
            .finish())
    }

    fn execute<A: InstalledAction<P>>(
        &self,
        session: &Session<P>,
        action: Action,
        shape: &ActionShape,
        subject: EntityId,
        mut run: Plan<A>,
    ) -> Result<Value, Error>
    where
        P: Declares<Declared, A>,
        A::Made: WireOutput,
        Error: From<A::Refusal>,
    {
        let proof = self.authenticate::<A>(session, &action, subject, run.intent())?;
        let context = Self::context::<A>(&action, subject)?;
        run = run.receipt_context(context);
        if let Some(key) = action.key(session.principal())? {
            run = run.keyed(key);
        }
        // Only a comparison of this audience's disclosed page can produce
        // 412. An action's own failed expectation may depend on a hidden row.
        let mismatch = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let run = if let Some(expected) = action.expected {
            let read = Representation::parse(&expected)?;
            let (_, query) = self.query_at(&read.path).map_err(|_| Error::Precondition)?;
            let Ok(codec::Projection::Page(page)) = &query.projection else {
                return Err(Error::Precondition);
            };
            if !A::ACTION.written().iter().any(|w| w.row() == page.entity) {
                return Err(Error::Precondition);
            }
            let required = (shape.reviewed && subject != session.principal()).then_some(subject);
            run.require_query(query.condition.ok_or(Error::Precondition)?(
                session,
                read,
                expected,
                required,
                mismatch.clone(),
            )?)
        } else {
            run
        };
        let mut encoded = None;
        session
            .execute_checked::<A, Error>(&run, proof.as_ref(), |output| {
                encoded = Some(shape.encode(output)?);
                Ok(())
            })
            .map_err(|err| {
                if let Error::Host(h) = &err {
                    if h.step_up_subject().is_some()
                        && let Some(proof) = proof.as_ref()
                    {
                        return Error::StepUp(Box::new(StepUpChallenge::new(
                            proof.intent(),
                            [GrantTarget::Entity(subject)],
                        )));
                    }
                    if mismatch.load(std::sync::atomic::Ordering::Relaxed) {
                        return Error::Precondition;
                    }
                }
                err
            })?;
        Ok(json!({"outcome":"Executed","result":encoded.ok_or(Error::Encoding)?}))
    }

    pub(crate) fn write(&self, session: &Session<P>, mut action: Action) -> Result<Value, Error> {
        let (path, route, verb) = self.action_at(&action.path)?;
        if matches!(verb, Some("plan" | "approve"))
            && (action.expected.is_some() || action.key.is_some())
        {
            return Err(Error::Invalid);
        }
        let payload = if matches!(verb, Some("execute" | "approve")) {
            if action.input.as_object().is_none_or(|o| o.len() != 2) {
                return Err(Error::Invalid);
            }
            action.input.get_mut("payload").ok_or(Error::Invalid)?
        } else {
            &mut action.input
        };
        table::bind(path, action.path.as_str(), &route.shape.input, payload)?;
        (route.write)(self, session, action, &route.shape)
    }
}

impl Action {
    fn key(&self, caller: EntityId) -> Result<Option<worth_query_host::IdempotencyKey>, Error> {
        let Some(key) = &self.key else {
            return Ok(None);
        };
        if key.trim().is_empty() || key.len() > 256 {
            return Err(Error::Invalid);
        }
        let raw = Derivation::new(Domain::HttpKey)
            .fixed(&caller.to_le_bytes())
            .framed(key.as_bytes())
            .finish();
        Ok(Some(worth_query_host::IdempotencyKey::unbounded(raw)))
    }
}
