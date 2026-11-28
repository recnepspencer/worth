//! Canonical ordering and exact duplicate elimination for retained facts.
use super::*;
use std::cmp::Ordering;

fn fact_tag(fact: &Fact) -> u8 {
    use worth_relational::facade::runtime::RelationalAdjacencyDirection as Dir;
    match fact {
        Fact::SourceReadAuthorization { .. } => 0,
        Fact::ManagedIndexSource { .. } => 1,
        Fact::ComponentSelection { .. } => 2,
        Fact::Aggregate { .. } => 3,
        Fact::DerivedSource { .. } => 4,
        Fact::StructuralWalk { .. } => 5,
        Fact::SourceEntity { .. } => 6,
        Fact::SourceAspectRevision { .. } => 7,
        Fact::SourceFieldRevision { .. } => 8,
        Fact::SourceAdjacencyRevision {
            direction: Dir::Outgoing,
            ..
        } => 9,
        Fact::SourceAdjacencyRevision {
            direction: Dir::Incoming,
            ..
        } => 10,
        Fact::PersistentNameHistory { .. } => 11,
        Fact::PersistentGroup { .. } => 12,
        _ => 13,
    }
}

fn cmp_source_fact(left: &Fact, right: &Fact) -> Ordering {
    let tag_ord = fact_tag(left).cmp(&fact_tag(right));
    if tag_ord != Ordering::Equal {
        return tag_ord;
    }
    match (left, right) {
        (
            Fact::SourceReadAuthorization { observation: a },
            Fact::SourceReadAuthorization { observation: b },
        ) => a.key().cmp(b.key()),
        (
            Fact::ManagedIndexSource { observation: a },
            Fact::ManagedIndexSource { observation: b },
        ) => a.key().cmp(b.key()),
        (
            Fact::ComponentSelection { observation: a },
            Fact::ComponentSelection { observation: b },
        ) => a.key().cmp(b.key()),
        (Fact::Aggregate { observation: a }, Fact::Aggregate { observation: b }) => {
            a.key().cmp(b.key())
        }
        (Fact::DerivedSource { observation: a }, Fact::DerivedSource { observation: b }) => {
            a.key().cmp(b.key())
        }
        (Fact::StructuralWalk { observation: a }, Fact::StructuralWalk { observation: b }) => {
            a.key().cmp(b.key())
        }
        (Fact::SourceEntity { entity_id: a }, Fact::SourceEntity { entity_id: b }) => a.cmp(b),
        (
            Fact::SourceAspectRevision {
                entity_id: ae,
                aspect: aa,
                ..
            },
            Fact::SourceAspectRevision {
                entity_id: be,
                aspect: ba,
                ..
            },
        ) => ae.cmp(be).then_with(|| aa.cmp(ba)),
        (
            Fact::SourceFieldRevision {
                entity_id: ae,
                locator: al,
                ..
            },
            Fact::SourceFieldRevision {
                entity_id: be,
                locator: bl,
                ..
            },
        ) => ae.cmp(be).then_with(|| al.cmp(bl)),
        (
            Fact::SourceAdjacencyRevision {
                anchor: aa,
                relation_kind: ar,
                ..
            },
            Fact::SourceAdjacencyRevision {
                anchor: ba,
                relation_kind: br,
                ..
            },
        ) => aa.cmp(ba).then_with(|| ar.cmp(br)),
        (
            Fact::PersistentNameHistory { read: a, .. },
            Fact::PersistentNameHistory { read: b, .. },
        ) => a.cmp(b),
        (Fact::PersistentGroup { read: a, .. }, Fact::PersistentGroup { read: b, .. }) => a.cmp(b),
        _ => Ordering::Equal,
    }
}

fn n_log2_n(count: usize) -> Option<u64> {
    if count <= 1 {
        return u64::try_from(count).ok();
    }
    let log2 = u64::from(usize::BITS - count.leading_zeros()).max(1);
    u64::try_from(count).ok()?.checked_mul(log2)
}

pub(super) fn deduplicate_facts(
    execution: &ExecutionRequest<'_, '_>,
    request: &WorthQueryRequestScope,
    mut facts: Vec<Fact>,
) -> Result<Vec<Fact>, FootprintStop> {
    let count = facts.len();
    if count <= 1 {
        return Ok(facts);
    }
    check_interruption(request)?;
    let dedup_work = n_log2_n(count).ok_or(FootprintStop::Execution(Cause::WorkCounterOverflow))?;
    SourceFactsAllocation::work(execution, dedup_work).map_err(map_cause)?;

    sort_and_deduplicate(&mut facts);
    check_interruption(request)?;
    Ok(facts)
}

/// Sorts `facts` canonically and drops exact duplicates only: two facts the
/// order cannot tell apart are both kept unless they are equal, so no fact
/// ever stands in for another.
pub(super) fn sort_and_deduplicate(facts: &mut Vec<Fact>) {
    facts.sort_unstable_by(cmp_source_fact);
    facts.dedup_by(|a, b| cmp_source_fact(a, b) == Ordering::Equal && a == b);
}
