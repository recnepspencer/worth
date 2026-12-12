//! A naming batch: operations whose inputs may be names other operations of
//! the same batch mint. Names are minted in Kahn order over those
//! derivation edges, so the result never depends on the order the batch was
//! written in (proved in `proofs/lean/relational/PersistentNaming.lean`).

use std::fmt;
use std::marker::PhantomData;

use worth_id::u32_to_usize;
use worth_value::PersistentNameId;

use super::name::{Discriminator, Grammar, NameHolder, NameKind, NameSpec, PersistentName};
use super::ops::Naming;
use super::posture::SplitPosture;
use crate::kernel::{check_order, kahn, MAX_BATCH};
use crate::Error;

/// A name an operation consumes: already on the branch, or minted earlier
/// in the batch by operation `op` (its `part`-th output).
pub enum NameInput<K> {
    Existing(PersistentName<K>),
    Minted { op: usize, part: u32 },
}

impl<K> Clone for NameInput<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for NameInput<K> {}

impl<K> fmt::Debug for NameInput<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Existing(name) => write!(f, "Existing({name:?})"),
            Self::Minted { op, part } => write!(f, "Minted {{ op: {op}, part: {part} }}"),
        }
    }
}

/// Whether a merge keeps one input's identity.
pub enum MergePosture<K> {
    /// The merged result continues this input's name.
    KeepParent(NameInput<K>),
    /// The merged result is a new name; every input retires.
    MintNew,
}

#[derive(Clone, Copy, Debug)]
enum Input {
    Existing(PersistentNameId),
    Minted { op: usize, part: u32 },
}

impl<K> From<NameInput<K>> for Input {
    fn from(input: NameInput<K>) -> Self {
        match input {
            NameInput::Existing(name) => Self::Existing(name.id()),
            NameInput::Minted { op, part } => Self::Minted { op, part },
        }
    }
}

#[derive(Clone, Debug)]
enum Step {
    Birth {
        holder: NameHolder,
        spec: NameSpec,
    },
    Preserve {
        name: Input,
        holder: NameHolder,
    },
    Split {
        name: Input,
        posture: SplitPosture,
        parts: Vec<(u64, NameHolder)>,
    },
    Merge {
        names: Vec<Input>,
        keeper: Option<Input>,
        holder: NameHolder,
    },
    Retire {
        name: Input,
    },
}

impl Step {
    fn inputs(&self) -> Vec<Input> {
        match self {
            Self::Birth { .. } => Vec::new(),
            Self::Preserve { name, .. } | Self::Split { name, .. } | Self::Retire { name } => {
                vec![*name]
            }
            Self::Merge { names, keeper, .. } => names.iter().chain(keeper).copied().collect(),
        }
    }
}

/// Naming operations of kind `K` applied together; each method returns the
/// index of its operation, for [`NameInput::Minted`].
pub struct NamingBatch<K> {
    steps: Vec<Step>,
    kind: PhantomData<fn() -> K>,
}

impl<K: NameKind> Default for NamingBatch<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: NameKind> NamingBatch<K> {
    pub fn new() -> Self {
        Self {
            steps: Vec::new(),
            kind: PhantomData,
        }
    }

    fn push(&mut self, step: Step) -> usize {
        self.steps.push(step);
        self.steps.len() - 1
    }

    /// Births the name `spec` mints, held by `holder`.
    pub fn birth(&mut self, holder: K::Target, spec: NameSpec) -> usize {
        self.push(Step::Birth {
            holder: K::holder(holder),
            spec,
        })
    }

    /// Moves a live name to `holder`.
    pub fn preserve(&mut self, name: NameInput<K>, holder: K::Target) -> usize {
        self.push(Step::Preserve {
            name: name.into(),
            holder: K::holder(holder),
        })
    }

    /// Splits a live name into `parts`, each a declared split
    /// discriminator of the name's scheme and the part's holder.
    pub fn split(
        &mut self,
        name: NameInput<K>,
        posture: SplitPosture,
        parts: &[(u64, K::Target)],
    ) -> usize {
        self.push(Step::Split {
            name: name.into(),
            posture,
            parts: parts.iter().map(|(d, h)| (*d, K::holder(*h))).collect(),
        })
    }

    /// Merges live names into one held by `holder`.
    pub fn merge(
        &mut self,
        names: &[NameInput<K>],
        posture: MergePosture<K>,
        holder: K::Target,
    ) -> usize {
        let keeper = match posture {
            MergePosture::KeepParent(keeper) => Some(keeper.into()),
            MergePosture::MintNew => None,
        };
        self.push(Step::Merge {
            names: names.iter().map(|name| (*name).into()).collect(),
            keeper,
            holder: K::holder(holder),
        })
    }

    pub fn retire(&mut self, name: NameInput<K>) -> usize {
        self.push(Step::Retire { name: name.into() })
    }

    /// Applies the batch; answers each operation's output names.
    pub(crate) fn apply(
        &self,
        naming: &mut Naming<'_>,
    ) -> Result<Vec<Vec<PersistentNameId>>, Error> {
        run_batch(&self.steps, K::TAG, naming)
    }
}

/// The order operations run in: Kahn's order over minted inputs, accepted
/// only after the verified order check.
fn mint_order(steps: &[Step]) -> Result<Vec<usize>, Error> {
    let n = steps.len();
    if n > MAX_BATCH {
        return Err(Error::Naming("a naming batch holds at most 16M operations"));
    }
    let mut consumers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (op, step) in steps.iter().enumerate() {
        for input in step.inputs() {
            if let Input::Minted { op: source, .. } = input {
                let Some(consumer) = consumers.get_mut(source) else {
                    return Err(Error::Naming(
                        "a minted input names an operation outside the batch",
                    ));
                };
                consumer.push(op);
            }
        }
    }
    let mut offsets = Vec::with_capacity(n + 1);
    let mut targets = Vec::new();
    offsets.push(0);
    for consumer in &consumers {
        targets.extend_from_slice(consumer);
        offsets.push(targets.len());
    }
    if targets.len() > MAX_BATCH {
        return Err(Error::Naming(
            "a naming batch holds at most 16M minted inputs",
        ));
    }
    let (order, _) =
        kahn(&offsets, &targets, n).ok_or(Error::Naming("minted inputs form a cycle"))?;
    if !check_order(&offsets, &targets, n, &order) {
        return Err(Error::Naming("the mint order failed its check"));
    }
    Ok(order)
}

fn run_batch(
    steps: &[Step],
    kind: u8,
    naming: &mut Naming<'_>,
) -> Result<Vec<Vec<PersistentNameId>>, Error> {
    let mut outputs: Vec<Vec<PersistentNameId>> = vec![Vec::new(); steps.len()];
    // The checked mint order is a permutation of the batch's operations.
    let outside = || Error::Naming("the mint order names an operation outside the batch");
    for op in mint_order(steps)? {
        let step = steps.get(op).ok_or_else(outside)?;
        let produced = run(step, kind, &outputs, naming)?;
        *outputs.get_mut(op).ok_or_else(outside)? = produced;
    }
    Ok(outputs)
}

fn run(
    step: &Step,
    kind: u8,
    outputs: &[Vec<PersistentNameId>],
    naming: &mut Naming<'_>,
) -> Result<Vec<PersistentNameId>, Error> {
    let resolve = |input: &Input| -> Result<PersistentNameId, Error> {
        match *input {
            Input::Existing(name) => Ok(name),
            Input::Minted { op, part } => outputs
                .get(op)
                .and_then(|output| output.get(u32_to_usize(part)))
                .copied()
                .ok_or(Error::Naming("a minted input names a missing part")),
        }
    };
    let check_kind = |naming: &mut Naming<'_>, name| -> Result<PersistentNameId, Error> {
        let record = naming.record(name)?;
        match record.kind == kind
            && naming
                .schema
                .scheme(record.scheme)?
                .entity_table()
                .is_none()
        {
            true => Ok(name),
            false => Err(Error::UnknownName(name)),
        }
    };
    Ok(match step {
        Step::Birth { holder, spec } => {
            if naming.schema.scheme(spec.scheme)?.entity_table().is_some() {
                return Err(Error::Naming("use the declared entity naming operations"));
            }
            vec![birth(naming, kind, spec, *holder)?.0]
        }
        Step::Preserve { name, holder } => {
            let name = check_kind(naming, resolve(name)?)?;
            naming.preserve(name, *holder)?;
            vec![name]
        }
        Step::Split {
            name,
            posture,
            parts,
        } => {
            let name = check_kind(naming, resolve(name)?)?;
            let (parent, _) = naming.live(name)?;
            let scheme = naming.schema.scheme(parent.scheme)?;
            let mut inputs = Vec::with_capacity(parts.len());
            for &(word, holder) in parts {
                scheme.admits_split(word)?;
                inputs.push((Discriminator::Finite(word), holder));
            }
            naming.split(parent, *posture, &inputs)?
        }
        Step::Merge {
            names,
            keeper,
            holder,
        } => {
            let mut inputs = Vec::with_capacity(names.len());
            for name in names {
                inputs.push(check_kind(naming, resolve(name)?)?);
            }
            let keeper = keeper.as_ref().map(resolve).transpose()?;
            vec![naming.merge(&inputs, keeper, *holder)?]
        }
        Step::Retire { name } => {
            let name = check_kind(naming, resolve(name)?)?;
            naming.retire(name)?;
            vec![name]
        }
    })
}

/// Births the name `spec` mints for `kind`, held by `holder`.
pub(crate) fn birth(
    naming: &mut Naming<'_>,
    kind: u8,
    spec: &NameSpec,
    holder: NameHolder,
) -> Result<(PersistentNameId, super::Birth), Error> {
    if !spec.authored {
        return Err(Error::Naming("an authored occurrence key is mandatory"));
    }
    if let Some(table) = naming.schema.scheme(spec.scheme)?.entity_table()
        && !matches!(holder, NameHolder::Entity(entity) if entity.table() == table)
    {
        return Err(Error::Naming(
            "a typed scheme names only its declared entity",
        ));
    }
    let record = Naming::born(&grammar_of(kind, spec), holder);
    let name = record.name;
    Ok((name, naming.birth(record)?))
}

/// The grammar a birth of `kind` by `spec` mints from.
pub(crate) fn grammar_of(kind: u8, spec: &NameSpec) -> Grammar<'_> {
    Grammar {
        kind,
        scheme: spec.scheme,
        occurrence: &spec.occurrence,
        roles: &spec.roles,
        parents: &[],
        discriminator: Discriminator::Finite(spec.discriminator),
    }
}
