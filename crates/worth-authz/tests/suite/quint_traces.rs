//! Conformance with the Quint model `proofs/quint/Rebac.qnt`: the real
//! `ClosureIndex::apply` and `Access::check`, driven through edge adds, a
//! diamond, a cycle, deny dominance and revocations, written as an ITF
//! trace, must equal `proofs/quint/conformance/rebac_closure.itf.json`,
//! which `tools/quint/run_quint.py trace` replays through `RebacTrace`. Set
//! `WORTH_BLESS_TRACES=1` to rewrite it after an intended change.

use worth_authz::{
    Ability, Audience, Authorizer, ClosureDelta, ClosureIndex, Decision, DenialReason, GrantTarget,
    RebacPolicy,
};

use super::world::{at, principal, row, FactWorld, MAIN};

const REBAC_TRACE: &str =
    include_str!("../../../../proofs/quint/conformance/rebac_closure.itf.json");

/// The model's principals and groups: `principal(1)` to `principal(4)`.
const NODES: [u64; 4] = [1, 2, 3, 4];

fn int(value: u64) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

/// One model step: an edge added or removed, or a grant to `u`.
#[derive(Clone, Copy)]
enum Step {
    Add(u64, u64),
    Remove(u64, u64),
    Allow(u64),
    Deny(u64),
}

/// The model's name for each decision `Access::check` returns.
fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Allowed => "allowed",
        Decision::Denied(DenialReason::ExplicitDeny) => "denied",
        Decision::Denied(DenialReason::NotGranted) => "notGranted",
        Decision::Denied(other) => panic!("the model grants no {other:?}"),
    }
}

/// One ITF state: the step, the maintained closure and every decision.
fn state(
    index: usize,
    step: (&str, u64, u64, bool),
    closure: &ClosureIndex,
    world: &FactWorld,
) -> String {
    let (op, u, v, allow) = step;
    let pairs: Vec<String> = closure
        .pairs()
        .map(|(from, to)| format!("{{ \"#tup\": [{}, {}] }}", int(from.slot()), int(to.slot())))
        .collect();
    let policy = RebacPolicy::new();
    let authorizer = Authorizer::new(world, &policy).with_membership_closure(closure);
    let target = row(1, 1);
    let decisions: Vec<String> = NODES
        .iter()
        .map(|&p| {
            let access = authorizer
                .access(Audience::new(principal(p), MAIN, at(0)))
                .expect("access");
            let decision = access.check(Ability::Read, target).expect("decision");
            format!("\"{}\"", decision_name(decision))
        })
        .collect();
    format!(
        "    {{ \"#meta\": {{ \"index\": {index} }}, \"op\": \"{op}\", \"u\": {}, \"v\": {}, \"allow\": {allow}, \"closure\": {{ \"#set\": [{}] }}, \"decisions\": [{}] }}",
        int(u),
        int(v),
        pairs.join(", "),
        decisions.join(", ")
    )
}

fn itf(states: &[String]) -> String {
    format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\", \"source\": \"crates/worth-authz/tests/suite/quint_traces.rs\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        states.join(",\n")
    )
}

fn same_as_committed(produced: &str) {
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        let path = format!(
            "{}/../../proofs/quint/conformance/rebac_closure.itf.json",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, produced).expect("bless trace");
        return;
    }
    assert_eq!(
        produced, REBAC_TRACE,
        "rebac_closure.itf.json no longer matches production; replay it through RebacTrace and bless"
    );
}

#[test]
fn rebac_closure_trace_matches_the_committed_model_trace() {
    // Membership 1 -> {2, 3} -> 4 is a diamond; 4 -> 1 closes a cycle through
    // it. Group 4 is allowed and group 3 denied; then the edges carrying the
    // deny are revoked one by one until reach to it ends.
    let script = [
        Step::Add(1, 2),
        Step::Add(1, 3),
        Step::Add(2, 4),
        Step::Add(3, 4),
        Step::Allow(4),
        Step::Deny(3),
        Step::Add(4, 1),
        Step::Remove(3, 4),
        Step::Remove(1, 3),
        Step::Remove(2, 4),
    ];
    let mut closure = ClosureIndex::new();
    let mut world = FactWorld::new();
    let target = GrantTarget::Entity(row(1, 1).entity());
    let mut states = vec![state(0, ("open", 0, 0, false), &closure, &world)];
    for (index, step) in script.into_iter().enumerate() {
        let observed = match step {
            Step::Add(u, v) | Step::Remove(u, v) => {
                let mut delta = ClosureDelta::new();
                let op = if let Step::Add(..) = step {
                    delta.add(principal(u), principal(v));
                    "add"
                } else {
                    delta.remove(principal(u), principal(v));
                    "remove"
                };
                let update = closure.apply(&delta).expect("delta applies");
                assert!(
                    !update.rebuilt(),
                    "the trace exercises rederivation, not rebuild"
                );
                (op, u, v, false)
            }
            Step::Allow(u) => {
                world.allow(principal(u), &[Ability::Read], target);
                ("grant", u, 0, true)
            }
            Step::Deny(u) => {
                world.deny(principal(u), &[Ability::Read], target);
                ("grant", u, 0, false)
            }
        };
        states.push(state(index + 1, observed, &closure, &world));
    }
    same_as_committed(&itf(&states));
}
