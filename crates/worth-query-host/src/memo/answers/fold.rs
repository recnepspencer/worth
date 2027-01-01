//! Folds over an acyclic relation. Every node is its own question, named by
//! the disclosed values and child answers it is computed from, so an edit
//! runs only the nodes whose inputs moved. A reader always walks the graph
//! it may see before a node's answer is looked up.
use std::sync::Arc;

use worth_exec::{ChargedBytes, Work};
use worth_id::EntityId;
use worth_query_decl::lowering::{Declares, Fold, WorthFold, WorthProducer};
use worth_query_decl::{
    lowering::decode_atomic, lowering::encode_atomic, lowering::FoldMode, lowering::FoldRegistry,
    lowering::FoldSubject, lowering::ReaderFold, lowering::ReadsFold, lowering::ReleasedFold,
    EntityRef,
};
use worth_relational::{FieldSelection, FoldEvidence, RecordedRead, RelationFold};
use worth_value::{RawBytes, Value, Whole};

use super::engine::{settled, Ended, Mode};
use super::{MemoWriter, ReadHead, Reads};
use crate::home::{Asks, Call, Pinned, Question, Recipe, Recipes};
use crate::read::JobContext;
use crate::Error;
use worth_query_runtime::stored_stamp as stamp;
use worth_query_runtime::Demanded;

/// A question about one root, answered from the graph below it.
const ROOT: u8 = 0;
/// A question about one node, naming everything it is computed from.
const NODE: u8 = 1;

fn asked<F: WorthFold>(kind: u8, named: &[u8]) -> Result<Question, Error> {
    let mut bytes = vec![kind];
    bytes.extend(named);
    let bytes = RawBytes::try_new(bytes)?;
    Ok((stamp(F::FOLD.producer()), bytes))
}

type Inputs<F> = FoldEvidence<Vec<Value>, Vec<Value>, <F as worth_value::FoldTypes>::Summary>;

fn evaluate<F: WorthFold>(inputs: &Inputs<F>) -> Result<Value, Error> {
    let corrupt = |_| worth_relational::Error::Corrupt("fold projection");
    let answer = inputs.apply::<F>(
        |node| F::project_node(node).map_err(corrupt),
        |edge| F::project_edge(edge).map_err(corrupt),
    )?;
    Ok(encode_atomic(&answer)?)
}

/// Walks what `pinned` shows below `root`, children first, and has `node`
/// answer each node from its named inputs.
fn walk<F: WorthFold>(
    pinned: &Pinned,
    view: &worth_relational::ReadView,
    work: &Work,
    root: EntityId,
    mut node: impl FnMut(Question, Inputs<F>) -> Result<Arc<Value>, Ended>,
) -> Result<Whole<F::Summary>, Ended> {
    let decl = worth_query_settle::installed_fold::<F>(&pinned.core.program, false)
        .map_err(Error::from)?;
    let lowered = &pinned.core.lowered;
    let relation = lowered.schema().relation(decl.along().kind().get());
    let relation = relation.map_err(Error::from)?;
    let (nodes, lines) = worth_query_settle::fold_fields(decl, |table| lowered.layout(table))
        .map_err(Error::from)?;
    let driver = RelationFold::<F>::new(relation, root).map_err(Error::from)?;
    driver
        .read::<Walked>(view, work, (&nodes, &lines), |id, inputs| {
            work.charge(1, ChargedBytes::ZERO).map_err(Ended::from)?;
            let question = asked::<F>(NODE, &inputs.recipe(id)?)?;
            let answer = node(question, inputs)?;
            Ok(Arc::new(decode_atomic(&answer).map_err(Error::from)?))
        })
        .map_err(|walked| walked.0)
}

/// What ended a walk, whichever crate refused.
struct Walked(Ended);
impl From<worth_relational::Error> for Walked {
    fn from(error: worth_relational::Error) -> Self {
        Self(Error::from(error).into())
    }
}
impl From<Error> for Walked {
    fn from(error: Error) -> Self {
        Self(error.into())
    }
}
impl From<Ended> for Walked {
    fn from(ended: Ended) -> Self {
        Self(ended)
    }
}

struct HostFoldRegistry<'a>(&'a mut Recipes);

impl FoldRegistry for HostFoldRegistry<'_> {
    /// Installs a fold as the question a recipe asks about one root.
    fn register<F: WorthFold>(&mut self) {
        if matches!(F::FOLD.mode(), FoldMode::Releases { .. }) {
            return;
        }
        self.0.derived(Recipe {
            decl: F::FOLD.producer(),
            typed: false,
            about: |_| Ok(None),
            run: Arc::new(answer_root::<F>),
            traced: false,
        });
    }
}

pub(crate) fn register_part_folds<P: worth_query_decl::lowering::ProgramScope>(
    recipes: &mut Recipes,
) {
    P::register_folds(&mut HostFoldRegistry(recipes));
}

/// Answers for a recipe. Which rows lie below the root is known only after
/// reading them, so any move of the relation or of a folded field walks the
/// graph again. The nodes still answer from what they are named by.
fn answer_root<F: WorthFold>(
    call: &Call<'_>,
    pinned: &Arc<Pinned>,
    question: &[u8],
) -> Result<Value, Ended> {
    let root = match question {
        [ROOT, id @ ..] => id.try_into().ok().map(EntityId::from_le_bytes),
        _ => None,
    };
    let root = root
        .ok_or(worth_relational::Error::Corrupt("fold question"))
        .map_err(Error::from)?;
    let folded = call.read(|| pinned.view()).map_err(Ended::from)?;
    observe::<F>(call, pinned)?;
    let answer = walk::<F>(pinned, &folded, call.work, root, |node, inputs| {
        let mut run = || evaluate::<F>(&inputs);
        let answers = call.ask(Asks::Node(node, &mut run))?;
        let missing = || Error::from(worth_relational::Error::Corrupt("fold node"));
        Ok(answers.into_iter().next().ok_or_else(missing)?)
    });
    let answer = call.ended(answer)?;
    Ok(encode_atomic(&answer).map_err(Error::from)?)
}

fn observe<F: WorthFold>(call: &Call<'_>, pinned: &Pinned) -> Result<(), Error> {
    let decl = worth_query_settle::installed_fold::<F>(&pinned.core.program, false)?;
    let along = decl.along();
    let lowered = &pinned.core.lowered;
    let (nodes, lines) = worth_query_settle::fold_fields(decl, |table| lowered.layout(table))?;
    let subject = worth_id::TableId::derive(along.from());
    let table = |table, aspects: Vec<_>| RecordedRead::Table {
        table,
        aspects: FieldSelection::Fields(aspects.into_iter().collect()),
        outputs: Default::default(),
    };
    let mut evidence = call.evidence.borrow_mut();
    evidence.observe(pinned, table(subject, nodes));
    evidence.observe(
        pinned,
        RecordedRead::Relation {
            relation: along.kind().get(),
        },
    );
    if along.is_identifiable() {
        evidence.observe(pinned, table(along.table(), lines));
    }
    Ok(())
}

impl<P, W: WorthProducer> Reads<'_, P, W> {
    /// The fold this recipe declares it reads, over what its reader may see
    /// below `root`. A hidden or absent root is undisclosed, and hidden
    /// lines and targets are treated as the fold's declared mode says. Holds
    /// until the folded value changes.
    pub fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Whole<F::Summary>, Demanded<W::Refusal>>
    where
        W: ReadsFold<F>,
    {
        ask_fold::<F>(self.inner.call, root).map_err(Demanded::widen)
    }
}

impl<P: worth_query_decl::lowering::ProgramScope> Reads<'_, P> {
    /// Read an installed reader fold on the same snapshot as the cursor fields.
    pub fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> super::Answer<Whole<F::Summary>>
    where
        P: Declares<Fold, F>,
    {
        let pin = self.inner.snapshot.pinned()?;
        worth_query_settle::installed_fold::<F>(&pin.core.program, false).map_err(Error::from)?;
        Ok(ask_fold::<F>(self.inner.call, root).map_err(Error::from)?)
    }
}

fn ask_fold<F: WorthFold<Audience = ReaderFold>>(
    call: &Call<'_>,
    root: EntityRef<FoldSubject<F>>,
) -> Result<Whole<F::Summary>, Demanded> {
    let question = call.read(|| asked::<F>(ROOT, &root.id().to_le_bytes()))?;
    let answers = call.ask(Asks::Questions(vec![question]))?;
    Ok(call.read(|| {
        let value = answers
            .first()
            .ok_or(worth_relational::Error::Corrupt("fold answer"))?;
        Ok(decode_atomic(value)?)
    })?)
}

impl<P> MemoWriter<P> {
    /// Save the entire completed fold through this home's memo writer.
    pub fn persist_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        job: &JobContext<'_, P>,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Whole<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.admit(job.head.pinned()?, F::FOLD.producer())?;
        job.fold_reader::<F>(root.id(), Mode::Persist)
    }
}

impl<P> ReadHead<P> {
    pub(crate) fn released_fold_inner<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        let pin = self.pinned()?;
        let decl = worth_query_settle::installed_fold::<F>(&pin.core.program, true)?;
        pin.read(|view| {
            if !view.exists(root.id())? {
                return Ok(None);
            }
            let value = crate::read::access::read_output(pin, view, root.id(), decl.name())?
                .ok_or(Error::release_unavailable())?;
            decode_atomic(&value)
                .map(Some)
                .map_err(|_| Error::release_unavailable())
        })
    }
}

impl<P, S> JobContext<'_, P, S> {
    /// Walk this job's disclosed graph under its own budget.
    pub fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Whole<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.fold_reader::<F>(root.id(), Mode::Ask)
    }

    /// The operator's own reading of a fold: the graph is walked for every
    /// call, and only its nodes are kept.
    fn fold_reader<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityId,
        mode: Mode,
    ) -> Result<Whole<F::Summary>, Error> {
        let pinned = &self.head.pinned;
        let work = self.work();
        let answer = settled(pinned, work, mode, |engine, at, left| {
            let view = pinned.view()?;
            let mut complete = true;
            let answer = walk::<F>(pinned, &view, at.work, root, |node, inputs| {
                let mut run =
                    |_: &Call<'_>, _: &Arc<Pinned>| evaluate::<F>(&inputs).map_err(Ended::from);
                let node = engine.node(at, &node, &mut run, left)?;
                complete &= node.covered;
                Ok(node.cached.value.clone())
            });
            left.observe(view);
            let answer = answer?;
            if !worth_query_runtime::fold_save(mode == Mode::Persist, pinned.is_attempt(), complete)
            {
                engine.save_nothing();
            }
            Ok((answer, None))
        })?;
        Ok(answer)
    }
}
