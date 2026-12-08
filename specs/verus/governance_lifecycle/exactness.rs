//! proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/elevation_lifecycle_effects.rs:1-90 sha256:ea012632ece3c8d7f251cc2954195d5aae91eb621ce3b7e7dbb659cd341cbc47
//! proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/elevation_lifecycle_facts.rs:1-314 sha256:00711cf32967fff4ecce068d710ec98544f51938bd2ee319d6d441bbd9bff351
//! proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/application_attempt/elevation_lifecycle_emission.rs:1-45 sha256:843da42e0448f0c669732c94528d2d9a2a383696c0379166ced16cba1d6e6353
//! proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/specialized.rs:89-131 sha256:bb60412f7013bcd06eecc0a4315461ceaf963dc22cbdf5ddef3d50f6bf90b18c
//! The checked keys represent the full payload of one selected effect or fact.
//! Effect keys retain entity selectors, fields, partition and ordered endpoints.
//! Secret initialization belongs to authored user records, never lifecycle effects.
//! Fact keys retain the observed selectors and values used by the matcher.

use vstd::prelude::*;

verus! {

struct Effect {
    // 0 = update, 1 = create entity, 2 = create relation, 3 = emit.
    tag: u8,
    payload: u64,
    secret_initialization: bool,
}

spec fn base_effect_matches(a: Effect, e: Effect) -> bool {
    a.tag < 3 && a.tag == e.tag && a.payload == e.payload
    && (a.tag != 1 || (!a.secret_initialization && !e.secret_initialization))
}

spec fn exact_effect_order(
    actual: Seq<Effect>,
    expected: Seq<Effect>,
    base_count: nat,
    emission: Option<u64>,
) -> bool {
    expected.len() == base_count
    && actual.len() == base_count + if emission.is_some() { 1nat } else { 0nat }
    && (forall|i: int| 0 <= i < base_count ==>
        #[trigger] base_effect_matches(actual[i], expected[i]))
    && match emission {
        None => true,
        Some(payload) => actual[base_count as int].tag == 3
            && actual[base_count as int].payload == payload,
    }
}

/// Exact positional matching of the base slice, then exactly one terminal
/// emission if declared. In particular, equal effect sets can be refused.
fn lifecycle_effects_are_exact(
    actual: &Vec<Effect>,
    expected: &Vec<Effect>,
    base_count: usize,
    emission: Option<u64>,
) -> (accepted: bool)
    ensures accepted <==> exact_effect_order(actual@, expected@, base_count as nat, emission),
{
    if expected.len() != base_count || actual.len() < base_count {
        return false;
    }
    let mut index = 0;
    while index < base_count
        invariant
            0 <= index <= base_count,
            expected@.len() == base_count,
            base_count <= actual@.len(),
            forall|i: int| 0 <= i < index ==>
                #[trigger] base_effect_matches(actual@[i], expected@[i]),
        decreases base_count - index,
    {
        let a = &actual[index];
        let e = &expected[index];
        if a.tag >= 3 || a.tag != e.tag || a.payload != e.payload
            || (a.tag == 1 && (a.secret_initialization || e.secret_initialization))
        {
            assert(!base_effect_matches(actual@[index as int], expected@[index as int]));
            return false;
        }
        index += 1;
    }
    match emission {
        None => actual.len() == base_count,
        Some(payload) => {
            if actual.len() - base_count != 1 {
                return false;
            }
            actual[base_count].tag == 3 && actual[base_count].payload == payload
        },
    }
}

#[derive(PartialEq, Eq)]
struct FactKey {
    // Observed field, absent field, adjacency, or ignored observation.
    tag: u8,
    selector: u64,
    value: u64,
}

spec fn same_fact(a: FactKey, b: FactKey) -> bool {
    a.tag == b.tag && a.selector == b.selector && a.value == b.value
}

spec fn exactly_once(rows: Seq<FactKey>, key: FactKey) -> bool {
    exists|i: int| 0 <= i < rows.len() && #[trigger] same_fact(rows[i], key)
        && (forall|j: int| 0 <= j < rows.len() && #[trigger] same_fact(rows[j], key) ==> j == i)
}

fn one_match(rows: &Vec<FactKey>, key: &FactKey) -> (one: bool)
    ensures one == exactly_once(rows@, *key),
{
    let mut found: Option<usize> = None;
    let mut index = 0;
    while index < rows.len()
        invariant
            index <= rows@.len(),
            match found {
                None => forall|j: int| 0 <= j < index ==> !#[trigger] same_fact(rows@[j], *key),
                Some(i) => i < index && same_fact(rows@[i as int], *key)
                    && (forall|j: int| 0 <= j < index && #[trigger] same_fact(rows@[j], *key)
                        ==> j == i),
            },
        decreases rows@.len() - index,
    {
        let observed = &rows[index];
        if observed.tag == key.tag && observed.selector == key.selector && observed.value == key.value {
            assert(same_fact(rows@[index as int], *key));
            if let Some(earlier) = found {
                assert(!exactly_once(rows@, *key)) by {
                    if exactly_once(rows@, *key) {
                        let witness = choose|i: int| 0 <= i < rows@.len()
                            && #[trigger] same_fact(rows@[i], *key)
                            && (forall|j: int| 0 <= j < rows@.len()
                                && #[trigger] same_fact(rows@[j], *key) ==> j == i);
                        assert(same_fact(rows@[earlier as int], *key));
                        assert(witness == earlier && witness == index);
                    }
                }
                return false;
            }
            found = Some(index);
        }
        index += 1;
    }
    if let Some(i) = found {
        assert(exists|j: int| j == i && 0 <= j < rows@.len()
            && #[trigger] same_fact(rows@[j], *key)
            && (forall|k: int| 0 <= k < rows@.len()
                && #[trigger] same_fact(rows@[k], *key) ==> k == j));
        true
    } else {
        false
    }
}

/// The fact matcher projects independent aspect guards before applying the
/// lifecycle cardinality and selector checks to the remaining observations.
/// The order of the projected rows does not affect any selector's count.
fn lifecycle_facts_are_exact(
    rows_without_guards: &Vec<FactKey>,
    expected: &Vec<FactKey>,
    declared_count: usize,
    guards_exact: bool,
) -> (accepted: bool)
    ensures accepted <==> guards_exact && rows_without_guards@.len() == declared_count
        && (forall|i: int| 0 <= i < expected@.len() ==>
            #[trigger] exactly_once(rows_without_guards@, expected@[i])),
{
    if !guards_exact || rows_without_guards.len() != declared_count {
        return false;
    }
    let mut index = 0;
    while index < expected.len()
        invariant
            index <= expected@.len(),
            guards_exact,
            rows_without_guards@.len() == declared_count,
            forall|i: int| 0 <= i < index ==>
                #[trigger] exactly_once(rows_without_guards@, expected@[i]),
        decreases expected@.len() - index,
    {
        if !one_match(rows_without_guards, &expected[index]) {
            assert(!exactly_once(rows_without_guards@, expected@[index as int]));
            return false;
        }
        index += 1;
    }
    true
}


enum WorkflowPublicationKind {
    DefinitionPublication,
    DefinitionRetirement,
    InstanceStart,
    Proposal,
    Advance,
    Cancellation,
    Deadline,
}

enum WorkflowAdmission {
    Readmitted,
    EntryDenied,
    ProgramRequired,
}

spec fn definition_readmission_first(kind: WorkflowPublicationKind) -> bool {
    matches!(kind, WorkflowPublicationKind::DefinitionPublication
        | WorkflowPublicationKind::DefinitionRetirement)
}

/// The two workflow entrances admit the same authority conjunction. They
/// preserve distinct first refusals when both authorities fail. Incarnation
/// is separately checked only by the membership-first entrance.
fn admit_workflow_publication(
    kind: WorkflowPublicationKind,
    installed: bool,
    incarnation: bool,
    presented: bool,
) -> (admission: WorkflowAdmission)
    ensures
        matches!(admission, WorkflowAdmission::Readmitted)
            <==> installed && presented && (definition_readmission_first(kind) || incarnation),
        matches!(admission, WorkflowAdmission::ProgramRequired)
            <==> !presented && (!definition_readmission_first(kind) || installed),
        matches!(admission, WorkflowAdmission::EntryDenied)
            <==> if definition_readmission_first(kind) {
                !installed
            } else {
                presented && (!installed || !incarnation)
            },
{
    match kind {
        WorkflowPublicationKind::DefinitionPublication | WorkflowPublicationKind::DefinitionRetirement => {
            if !installed {
                WorkflowAdmission::EntryDenied
            } else if !presented {
                WorkflowAdmission::ProgramRequired
            } else {
                WorkflowAdmission::Readmitted
            }
        }
        _ => {
            if !presented {
                WorkflowAdmission::ProgramRequired
            } else if !incarnation || !installed {
                WorkflowAdmission::EntryDenied
            } else {
                WorkflowAdmission::Readmitted
            }
        }
    }
}
}
