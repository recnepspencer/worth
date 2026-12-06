//! Check the installed contracts that would let a fresh evaluation read prior output.
use super::{denial, DeclaredProducerBinding, DenialKind};
use crate::domain_computation::primary_graph::application_contribution::WorthQueryApplicationProducerBinding;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationOutputContract,
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationMutationBinding,
    WorthQueryInstalledApplicationQueryBinding, WorthQueryOperationGraphReadScope as Read,
    WorthQueryReadGraphPlanningContract,
};

impl DeclaredProducerBinding {
    pub(in super::super) fn admits_execution(&self, fresh: bool) -> bool {
        if fresh {
            self.fresh_evaluation
        } else {
            !self.merge_only
        }
    }
}

impl<Schema> super::WorthQueryInstalledApplicationProducerRegistry<Schema> {
    pub(crate) fn split_family_history_cutoff(
        &self,
        family: crate::equality_type_id::EqualityTypeId,
        cutoff: Option<worth_relational::facade::history::CommitId>,
    ) -> Option<worth_relational::facade::history::CommitId> {
        cutoff.filter(|_| {
            self.entries.values().any(|entry| {
                entry.declaration.output_family_type == family && entry.declaration.merge_only
            })
        })
    }

    /// Each output family with fresh evaluation for every supported case, with
    /// the column its source query is scoped by.
    pub fn fresh_output_families(
        &self,
    ) -> std::collections::BTreeMap<String, (String, String, String)> {
        let mut fresh_cases = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        let declared = || self.entries.values().map(|entry| &entry.declaration);
        for producer in declared().filter(|producer| producer.fresh_evaluation) {
            fresh_cases
                .entry(&producer.output_family)
                .or_default()
                .extend(producer.applicability.iter().copied());
        }
        declared()
            .filter(|producer| {
                fresh_cases
                    .get(&producer.output_family)
                    .is_some_and(|cases| producer.supported.iter().all(|case| cases.contains(case)))
            })
            .map(|producer| {
                (
                    producer.output_family.clone(),
                    producer.source_scope.clone(),
                )
            })
            .collect()
    }
}

pub(super) fn check_observation_contract(
    declared: &DeclaredProducerBinding,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if (!declared.merge_only && !declared.settled_upstream_families.is_empty())
        || (declared.merge_only
            && (!declared.fresh_evaluation
                || !declared.input_reuse.is_some_and(|reuse| {
                    reuse.determinism()
                        == worth_foundational::facade::DeterminismContract::CanonicalBitwise
                })))
        || (declared.fresh_evaluation
            && (declared
                .predecessor_reads
                .as_ref()
                .is_some_and(|reads| !reads.is_empty())
                || declared
                    .original_reads
                    .as_ref()
                    .is_some_and(|reads| !reads.is_empty())))
    {
        return Err(denial(
            DenialKind::ProducerBindingMeaningMismatch,
            &declared.identity,
        ));
    }
    Ok(())
}

/// What one operation read reveals of the producer's prior output.
#[derive(Clone, Copy, Debug)]
enum OutputRead<'a, Path> {
    /// A read of no output record.
    Elsewhere,
    /// Which output record a producer keeps: not what it computes.
    Identity,
    /// Reads whose output instances require settlement custody at execution.
    DeclaredUpstream,
    /// Fields of one output aspect, or the whole of it.
    Fields { whole: bool, paths: &'a [Path] },
    /// An edge with an output at either end, or a dependency closure no one
    /// projection represents: nothing shows it leaves the prior output unread.
    Unbounded,
}

/// Whether a fresh evaluation may make `read`. Writing an existing field needs
/// its observed value, and that observation is not an input; any other read of
/// an output reads what an earlier run wrote.
fn admits_read<Path>(read: OutputRead<'_, Path>, written: impl Fn(&Path) -> bool) -> bool {
    match read {
        OutputRead::Elsewhere | OutputRead::Identity | OutputRead::DeclaredUpstream => true,
        OutputRead::Fields { whole, paths } => {
            !whole && !paths.is_empty() && paths.iter().all(written)
        }
        OutputRead::Unbounded => false,
    }
}

/// Whether a fresh evaluation may run `operation`: every read admitted, each
/// against the fields its own aspect is written in, and no external effect,
/// which no merge could set aside.
fn admits_operation<'a, Path: 'a, Written: Fn(&Path) -> bool>(
    reads: impl IntoIterator<Item = (OutputRead<'a, Path>, Written)>,
    external_effect: bool,
) -> bool {
    !external_effect
        && reads
            .into_iter()
            .all(|(read, written)| admits_read(read, written))
}

#[cfg(test)]
#[path = "fresh_evaluation/admission_tests.rs"]
mod admission_tests;

pub(super) fn check_operation<S, B>(
    mutation: &WorthQueryInstalledApplicationMutationBinding<S, B::Operation>,
    source: &WorthQueryInstalledApplicationQueryBinding<
        S,
        super::super::ProducerSourceBinding<S, B>,
    >,
    output_kinds: impl Fn(&str) -> bool,
    upstream_kinds: impl Fn(&str) -> bool,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
where
    S: ApplicationSchema,
    B: WorthQueryApplicationProducerBinding<S>,
{
    if !B::FRESH_EVALUATION {
        return Ok(());
    }

    type Output<S, B> =
        <<B as WorthQueryApplicationProducerBinding<S>>::Operation as ApplicationMutationBinding<
            S,
        >>::Output;
    let is_own_output = |entity: &str| {
        Output::<S, B>::ROLES
            .iter()
            .any(|role| role.entity() == entity)
            || Output::<S, B>::ROLE_FAMILIES
                .iter()
                .any(|family| family.entity() == entity)
    };
    let is_output = |entity: &str| is_own_output(entity) || (B::MERGE_ONLY && output_kinds(entity));
    let operation = mutation.operation().contracts();
    let source = source.query();
    let query = source.read_graph();
    let overlap = operation.read_touch_overlap();
    let overlapping = overlap.reads();
    let reads = overlapping.iter().map(|read| {
        let written = move |path: &_| overwrites(read, path, overlap.touches());
        (
            classify(read, &is_output, &is_own_output, &upstream_kinds),
            written,
        )
    });
    let external = operation.external_effect().is_declared();
    let operation_admitted = operation.managed_index_reads().is_empty()
        && !operation.has_shared_owner_managed_index_reads()
        && admits_operation(reads, external);
    let expanded_source = B::MERGE_ONLY
        && (query.managed_index_selection().is_some()
            || query.component_selection().is_some()
            || query.orbit().is_some()
            || !query.root_paths().is_empty()
            || query
                .related_predicates()
                .iter()
                .any(|edge| is_output(edge.from()) || is_output(edge.to())));
    let source_reads_output = expanded_source
        || is_output(source.scope_entity())
        || is_output(query.root_entity())
        || query
            .projections()
            .iter()
            .any(|read| is_output(read.entity()))
        || query
            .relations()
            .iter()
            .any(|read| is_output(read.from()) || is_output(read.to()))
        || query
            .predicates()
            .iter()
            .any(|read| is_output(read.field().0))
        || query
            .ordering()
            .iter()
            .any(|read| is_output(read.field().0));

    if !operation_admitted || source_reads_output {
        return Err(denial(
            DenialKind::ProducerBindingMeaningMismatch,
            B::IDENTITY,
        ));
    }
    Ok(())
}

/// Whether the operation writes `path` of the aspect `read` projects.
fn overwrites(
    read: &Read,
    path: &worth_foundational::facade::CanonicalFieldPath,
    touches: &[worth_query_installation::facade::WorthQueryOperationTouchScope],
) -> bool {
    use worth_query_installation::facade::WorthQueryOperationTouchScope as Touch;
    let Read::NativeProjection(projection) = read else {
        return false;
    };
    touches.iter().any(|touch| match touch {
        Touch::WriteField(write) => {
            write.entity() == projection.entity().semantic_key()
                && write.contract().key() == projection.aspect()
                && write.field_path() == path
        }
        _ => false,
    })
}

/// What `read` reveals of the producer's prior output.
fn classify<'r>(
    read: &'r Read,
    is_output: &impl Fn(&str) -> bool,
    is_own_output: &impl Fn(&str) -> bool,
    upstream: &impl Fn(&str) -> bool,
) -> OutputRead<'r, worth_foundational::facade::CanonicalFieldPath> {
    match read {
        Read::Entity(read) if upstream(read.semantic_key()) => OutputRead::DeclaredUpstream,
        Read::NativeProjection(read) if upstream(read.entity().semantic_key()) => {
            OutputRead::DeclaredUpstream
        }
        Read::Entity(read) if is_own_output(read.semantic_key()) => OutputRead::Identity,
        Read::NativeProjection(projection) if is_own_output(projection.entity().semantic_key()) => {
            let mask = projection.projection().mask();
            OutputRead::Fields {
                whole: mask.is_whole_aspect(),
                paths: mask.paths(),
            }
        }
        Read::Entity(read) if is_output(read.semantic_key()) => OutputRead::Unbounded,
        Read::NativeProjection(read) if is_output(read.entity().semantic_key()) => {
            OutputRead::Unbounded
        }
        Read::DerivedSource(_) | Read::Components(_) => OutputRead::Unbounded,
        Read::Entity(_) | Read::NativeProjection(_) => OutputRead::Elsewhere,
        Read::Relation(relation) => classify_relation(relation, is_output, upstream),
        Read::RelationField(column) => classify_relation(column.relation(), is_output, upstream),
    }
}

fn classify_relation(
    relation: &worth_query_installation::facade::WorthQueryOperationRelationReadScope,
    is_output: &impl Fn(&str) -> bool,
    upstream: &impl Fn(&str) -> bool,
) -> OutputRead<'static, worth_foundational::facade::CanonicalFieldPath> {
    let (from, to) = (relation.from(), relation.to());
    if (upstream(from) || upstream(to))
        && (!is_output(from) || upstream(from))
        && (!is_output(to) || upstream(to))
    {
        OutputRead::DeclaredUpstream
    } else if is_output(from) || is_output(to) {
        OutputRead::Unbounded
    } else {
        OutputRead::Elsewhere
    }
}
