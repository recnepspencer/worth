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
use worth_query_host::{
    action_intent, FreshAuthProof, GrantTarget, InstalledAction, IntentDigest, Run, Session,
};

/// Selected by worth_program! from the action's own declaration.
#[doc(hidden)]
pub struct ActionRoute<const REVIEWED: bool, const QUORUM: bool>;

impl ActionRoute<false, false> {
    pub fn mount<P, A>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Declared, A>,
        A: InstalledAction<P, Basis = Latest>,
        A::Output: WireOutput,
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
        A::Output: WireOutput,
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
                let proof = router.proof(session, &action, &input)?;
                let key = action
                    .key::<A>(session.principal(), subject)?
                    .ok_or(Error::ReviewRequired)?;
                let head = session.review_position()?;
                let run = Run::reviewed(&head, key, input);
                router.execute(session, action, shape, subject, run, proof.as_ref())
            }),
        )
    }
}

impl ActionRoute<false, true> {
    pub fn mount<P, A>(router: &mut WorthHttpRouter<P>, path: &'static str) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Declared, A>,
        A: InstalledAction<P> + Approves,
        A::Output: WireOutput,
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
                let plan = session.plan_action(codec::decode_action::<A>(payload)?)?;
                let digest = plan.digest().to_string();
                if verb == "plan" {
                    return Ok(json!({"digest":digest,"review":payload}));
                }
                if action.input.get("digest").and_then(Value::as_str) != Some(&digest) {
                    return Err(Error::Precondition);
                }
                if verb == "approve" {
                    let vote = session.branches().approve(plan.proposal())?;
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
                let subject = plan.subject().id();
                let proof = router.authenticate::<A>(
                    session,
                    &action,
                    subject,
                    plan.proposal().intent(),
                )?;
                let run = Run::approved(&plan);
                router.execute(session, action, shape, subject, run, proof.as_ref())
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
        A::Output: WireOutput,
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
                let proof = router.proof(session, &action, &input)?;
                router.execute(
                    session,
                    action,
                    shape,
                    subject,
                    Run::fresh(input),
                    proof.as_ref(),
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
        A::Output: WireOutput,
    {
        let shape = ActionShape::of::<A, A::Output>()?;
        let action = MountedAction { shape, write };
        self.insert(path, RouteEntry::Json(Methods::post(action)))
    }

    fn proof<A: InstalledAction<P>>(
        &self,
        session: &Session<P>,
        action: &Action,
        input: &A,
    ) -> Result<Option<FreshAuthProof>, Error> {
        if A::ACTION.fresh_auth_policy().is_none() {
            return Ok(None);
        }
        let actor = session.principal();
        let intent = action_intent(actor, codec::decode_action::<A>(&action.input)?)?;
        self.authenticate::<A>(session, action, input.subject(actor).into(), intent)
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

    fn execute<'a, A: InstalledAction<P>>(
        &self,
        session: &'a Session<P>,
        action: Action,
        shape: &ActionShape,
        subject: EntityId,
        mut run: Run<'a, A>,
        proof: Option<&'a FreshAuthProof>,
    ) -> Result<Value, Error>
    where
        P: Declares<Declared, A>,
        A::Output: WireOutput,
        Error: From<A::Refusal>,
    {
        if !shape.reviewed
            && let Some(key) = action.key::<A>(session.principal(), subject)?
        {
            run = run.with_request_key(key);
        }
        if let Some(proof) = proof {
            run = run.with_proof(proof);
        }
        // Only a comparison of this audience's disclosed page can produce
        // 412. An action's own failed expectation may depend on a hidden row.
        let mut mismatch = false;
        let run = if let Some(expected) = action.expected {
            let read = Representation::parse(&expected)?;
            let (_, query) = self.query_at(&read.path).map_err(|_| Error::Precondition)?;
            let Ok(codec::Projection::Page(page)) = &query.projection else {
                return Err(Error::Precondition);
            };
            if !A::ACTION.written().iter().any(|w| w.row() == page.entity)
                && !A::ACTION.read_rows().contains(&page.entity)
            {
                return Err(Error::Precondition);
            }
            let required = (shape.reviewed && subject != session.principal()).then_some(subject);
            run.require_query(query.condition.ok_or(Error::Precondition)?(
                session,
                read,
                expected,
                required,
                &mut mismatch,
            )?)
        } else {
            run
        };
        let mut encoded = None;
        let acted = session
            .act_checked::<A, Error>(run, |output| {
                encoded = Some(shape.encode(output)?);
                Ok(())
            })
            .map_err(|err| {
                if let Error::Host(h) = &err {
                    if h.step_up_subject().is_some()
                        && let Some(proof) = proof
                    {
                        return Error::StepUp(Box::new(StepUpChallenge::new(
                            proof.intent(),
                            [GrantTarget::Entity(subject)],
                        )));
                    }
                    if mismatch {
                        return Error::Precondition;
                    }
                }
                err
            })?;
        Ok(match super::acted_error(acted)? {
            Some(_) => json!({"outcome":"Executed","result":encoded.ok_or(Error::Encoding)?}),
            None => json!({"outcome":"Replayed","committed":true,"route":action.path}),
        })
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
    fn key<A: WorthAction>(
        &self,
        caller: EntityId,
        subject: EntityId,
    ) -> Result<Option<worth_query_host::RunKey>, Error> {
        if self.key.is_none() && !A::ACTION.is_reviewed() {
            return Ok(None);
        }
        let request = Derivation::new(Domain::HttpRequest)
            .framed(self.path.as_bytes())
            .framed(A::ACTION.name().as_bytes())
            .fixed(&subject.to_le_bytes())
            .framed(&wire::canonical(&self.input)?)
            .framed(self.expected.as_deref().unwrap_or_default().as_bytes())
            .finish();
        let key = match &self.key {
            Some(k) if k.trim().is_empty() || k.len() > 256 => return Err(Error::Invalid),
            Some(k) => k.as_bytes(),
            None => &request,
        };
        let raw = Derivation::new(Domain::HttpKey)
            .fixed(&caller.to_le_bytes())
            .framed(key)
            .finish();
        Ok(Some(
            worth_query_host::RunKey::unbounded(raw).with_request(request),
        ))
    }
}
