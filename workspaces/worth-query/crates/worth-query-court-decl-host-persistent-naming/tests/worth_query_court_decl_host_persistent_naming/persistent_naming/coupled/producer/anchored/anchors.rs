//! What the anchored output's capture resolves and what each capture run
//! saw, both kept per court thread: a court's edits capture on the thread
//! that runs them, so parallel courts never share anchors.
use super::*;
use std::cell::RefCell;
use worth_query_decl::facade::application_naming::{
    NameResolutionDenial, NameSelection, ResolvedName,
};
use worth_query_host::facade::application_naming::{
    ExecutionNameResolveDenial, WorthQueryDecisionNameDenial, WorthQueryDecisionNameResolution,
};

/// One held-name read a capture makes.
#[derive(Clone, Debug)]
pub enum Read {
    /// `resolve` across every owner.
    Anywhere(WorthQueryName<Member>, NameSelection),
    /// `resolve_in` the model with this key, under `Exact`.
    In(String, WorthQueryName<Member>),
    /// `resolve` under `Exact`, repeated until a read is refused.
    Exhaust(WorthQueryName<Member>),
}

#[derive(Clone, Debug, Default)]
pub struct Anchors {
    pub reads: Vec<Read>,
    /// Discard a refused read and finish the capture anyway.
    pub discard: bool,
}

/// What one read gave the capture, records read back through the capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    Exact {
        key: String,
        value: u64,
    },
    Plural(Vec<String>),
    /// The owners' model keys of each live candidate.
    NotInOwner(Vec<Vec<String>>),
    /// The read itself was refused.
    Refused(WorthQueryDecisionNameDenial),
    Other(String),
}

/// The capture's owned payload. The decision only counts runs, so it
/// carries nothing.
pub struct Captured;
impl worth_execution::ChargedBytes for Captured {
    fn additional_charged_bytes(&self) -> u64 {
        0
    }
}

thread_local! {
    static ANCHORS: RefCell<Anchors> = RefCell::default();
    static CAPTURED: RefCell<Vec<Vec<Answer>>> = const { RefCell::new(Vec::new()) };
}

/// Has every later capture on this thread make `anchors`.
pub fn anchor(anchors: Anchors) {
    ANCHORS.with(|slot| *slot.borrow_mut() = anchors);
}

/// The answers of each capture on this thread since the last call, in run
/// order.
pub fn captured() -> Vec<Vec<Answer>> {
    CAPTURED.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

type Reader<'call, 'reader, 'runtime, B> =
    WorthQueryProducerInputReader<'call, 'reader, 'runtime, Schema, B, super::Capture>;
type Data = WorthQueryCapturedProducerInputs<Schema, super::Capture, Captured>;

pub(super) fn capture<B>(reader: &mut Reader<'_, '_, '_, B>) -> Result<Data, HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<Schema>,
    Member: OperationReads<B::Operation>,
{
    let anchors = ANCHORS.with(|slot| slot.borrow().clone());
    let mut answers = Vec::new();
    let read = read_all(reader, &anchors, &mut answers);
    CAPTURED.with(|log| log.borrow_mut().push(answers));
    read?;
    reader.finish(Captured)
}

fn read_all<B>(
    reader: &mut Reader<'_, '_, '_, B>,
    anchors: &Anchors,
    answers: &mut Vec<Answer>,
) -> Result<(), HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<Schema>,
    Member: OperationReads<B::Operation>,
{
    for read in &anchors.reads {
        let resolved = match read {
            Read::Anywhere(held, selection) => reader.resolve(held, selection),
            Read::In(model, held) => {
                let owner =
                    reader.resolve_entity(ModelFactsRow::select_modelkey(), model.clone())?;
                reader.resolve_in(&owner, held, &NameSelection::Exact)
            }
            Read::Exhaust(held) => exhaust(reader, held),
        };
        match resolved {
            Ok(resolved) => answers.push(answer(reader, resolved)?),
            Err(refused) => {
                answers.push(refusal(&refused));
                if !anchors.discard {
                    return Err(refused);
                }
            }
        }
    }
    Ok(())
}

/// Resolves `held` until a read is refused; a bounded number of answers
/// means the budget never ran out.
fn exhaust<B>(
    reader: &mut Reader<'_, '_, '_, B>,
    held: &WorthQueryName<Member>,
) -> Result<WorthQueryDecisionNameResolution<Schema, Member>, HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<Schema>,
    Member: OperationReads<B::Operation>,
{
    let mut last = reader.resolve(held, &NameSelection::Exact)?;
    for _ in 0..super::phases::PRESERVE_WORK {
        last = reader.resolve(held, &NameSelection::Exact)?;
    }
    Ok(last)
}

fn answer<B>(
    reader: &mut Reader<'_, '_, '_, B>,
    resolved: WorthQueryDecisionNameResolution<Schema, Member>,
) -> Result<Answer, HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<Schema>,
{
    let key = || select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey");
    Ok(match resolved {
        Ok(ResolvedName::Exact(member)) => Answer::Exact {
            key: reader.field(&member, key())?.unwrap_or_default(),
            value: reader.field(&member, value())?.unwrap_or_default(),
        },
        Ok(ResolvedName::Plural(members)) => {
            let mut keys = Vec::new();
            for member in &members {
                keys.push(reader.field(member, key())?.unwrap_or_default());
            }
            keys.sort();
            Answer::Plural(keys)
        }
        Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::NoCandidateInOwner {
            candidates,
        })) => {
            let mut owners = Vec::new();
            for candidate in &candidates {
                let mut keys = Vec::new();
                for owner in candidate.owners() {
                    let model = reader.field(owner, ModelFactsRow::select_modelkey())?;
                    keys.push(model.unwrap_or_default());
                }
                owners.push(keys);
            }
            Answer::NotInOwner(owners)
        }
        other => Answer::Other(format!("{other:?}")),
    })
}

/// The typed name-read refusal a refused read carries through the capture's
/// stop.
fn refusal(refused: &HandlerExecutionDenial) -> Answer {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(refused);
    while let Some(current) = cause {
        if let Some(denial) = current.downcast_ref::<WorthQueryDecisionNameDenial>() {
            return Answer::Refused(denial.clone());
        }
        cause = current.source();
    }
    Answer::Other(refused.to_string())
}
