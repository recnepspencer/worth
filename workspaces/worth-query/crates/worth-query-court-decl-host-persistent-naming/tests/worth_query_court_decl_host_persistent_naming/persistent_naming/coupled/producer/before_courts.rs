//! A producer resolves held names at a basis before its edit, on a Memory and a
//! Directory Home: its answer is what the name designated there, as handles
//! qualified by that basis, and a refused read refuses the edit.
use super::before_reads::{
    homes, observed, read_before, Answer, Basis, Observed, ReadPlan, Through,
};
use super::*;
use crate::persistent_naming::projection_reads::{authored, split};
use outputs::resolution;
use probe::Observation;
use worth_query_decl::facade::application_naming::NameSelection;
use worth_query_host::facade::application_naming::WorthQueryDecisionNameDenial;
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

impl World {
    fn edit_member(&self, key: &str, value: u64, token: &str) {
        let edit = edit::Edit {
            key: key.to_owned(),
            value,
        };
        let outcome = self
            .request()
            .advanced()
            .mutate(edit::member::Intent(edit))
            .without_source()
            .idempotency(&token.to_owned())
            .execute_in_program(&self.host, ExecutionAllocationPolicy::SystemAllocation)
            .unwrap();
        assert!(
            matches!(outcome, outputs::Outcome::Committed { .. }),
            "{token}: {outcome:?}"
        );
    }

    /// Edits model `a` to `value`; its producer publishes.
    fn publish(&self, value: u64) {
        let outcome = self.shape("a", value, false, &format!("before-{value}"));
        assert!(
            matches!(outcome, outputs::Outcome::Committed { .. }),
            "{value}: {outcome:?}"
        );
    }

    /// Publishes `value`, and what its Preserve read of `plan`.
    fn published_reading(&self, value: u64, plan: ReadPlan) -> Observed {
        read_before(value, plan);
        self.publish(value);
        observed(value).expect("the Preserve read its plan")
    }

    /// What the Preserve for `value` read of `plan` before it refused the
    /// edit, which committed nothing.
    fn refused_reading(&self, value: u64, plan: ReadPlan) -> Vec<Answer> {
        let before = (self.model_value("a"), self.member_value(&primary_key("a")));
        read_before(value, plan);
        let outcome = self.try_shape("a", value, false, &format!("before-{value}"));
        assert!(
            !matches!(outcome, Ok(outputs::Outcome::Committed { .. })),
            "{value}: {outcome:?}"
        );
        assert_eq!(
            (self.model_value("a"), self.member_value(&primary_key("a"))),
            before,
            "{value}: no effect"
        );
        observed(value).expect("the Preserve read its plan").answers
    }
}

/// Resolves `names` under `Exact` at the producer's predecessor.
fn predecessor(names: &[WorthQueryName<Member>]) -> ReadPlan {
    ReadPlan {
        basis: Basis::Predecessor,
        through: Through::Names,
        held: names
            .iter()
            .map(|name| (*name, NameSelection::Exact))
            .collect(),
        current: None,
    }
}

/// Resolves `names` at the basis the edit was admitted on.
fn admitted(held: Vec<(WorthQueryName<Member>, NameSelection)>) -> ReadPlan {
    ReadPlan {
        basis: Basis::Admitted,
        through: Through::Names,
        held,
        current: None,
    }
}

fn exact(key: &str, value: u64) -> Answer {
    Answer::Exact {
        key: key.to_owned(),
        value,
        is_current: None,
    }
}

#[test]
fn a_predecessor_resolves_a_name_to_its_record_as_the_previous_run_consumed_it() {
    for world in homes() {
        let [body, _] = authored(&world, "before-published");
        world.edit_member("body", 500, "before-body-old");
        world.publish(4701);
        world.edit_member("body", 600, "before-body-new");
        let plan = ReadPlan {
            current: Some("body".into()),
            ..predecessor(&[body])
        };
        let seen = world.published_reading(4702, plan.clone());
        // One record, with its value then and its value now.
        assert_eq!(
            seen.answers,
            [Answer::Exact {
                key: "body".into(),
                value: 500,
                is_current: Some(true),
            }]
        );
        assert_eq!(seen.current_value, Some(600));
        // The next run's predecessor is the run that just published.
        let seen = world.published_reading(4703, plan);
        assert!(
            matches!(&seen.answers[..], [Answer::Exact { value: 600, .. }]),
            "{seen:?}"
        );
    }
}

#[test]
fn a_predecessor_resolves_names_the_current_world_has_split_and_retired() {
    for world in homes() {
        let [body, tool] = authored(&world, "before-ended-names");
        world.edit_member("body", 500, "before-ended-body");
        world.edit_member("tool", 700, "before-ended-tool");
        world.publish(4711);
        split(&world, "before-ended-names", tool);
        world.committed("before-ended", candidate::retired("tool", tool));
        probe::hold("before-ended", "body", body);
        probe::hold("before-ended", "tool", tool);
        let now = world.probe("before-ended", &["left", "right"], 2);
        assert!(
            matches!(resolution(&now, "body"), Observation::Ambiguous { .. }),
            "{now:?}"
        );
        assert!(
            matches!(resolution(&now, "tool"), Observation::Retired { .. }),
            "{now:?}"
        );
        let seen = world.published_reading(4712, predecessor(&[body, tool]));
        assert_eq!(seen.answers, [exact("body", 500), exact("tool", 700)]);
        // The run that just published consumed neither record: an envelope
        // answers no name that rests on ended records.
        assert_eq!(
            world.refused_reading(4713, predecessor(&[body])),
            [Answer::Refused(
                WorthQueryDecisionNameDenial::CandidateNameHistory
            )]
        );
        world.publish(4714);
    }
}

#[test]
fn the_admitted_basis_resolves_a_split_and_a_retired_name_as_its_selection_asks() {
    // Born only in this neighbouring world.
    let neighbour = World::install();
    neighbour.committed(
        "before-neighbour",
        candidate::created("elsewhere", "before-elsewhere"),
    );
    let elsewhere = neighbour.names("before-neighbour", &["elsewhere"], 0)[0];
    for world in homes() {
        let [body, tool] = authored(&world, "before-choice");
        world.publish(4731);
        let [left, right] = split(&world, "before-choice", tool);
        world.committed("before-admitted", candidate::retired("tool", tool));
        let seen = world.published_reading(
            4732,
            admitted(vec![
                (body, NameSelection::Exact),
                (body, NameSelection::AllDescendants),
                (tool, NameSelection::Exact),
                (elsewhere, NameSelection::Exact),
            ]),
        );
        let mut candidates = vec![(left, keys(&["a"])), (right, keys(&["b"]))];
        candidates.sort_by_key(|(name, _)| *name);
        assert_eq!(
            seen.answers,
            [
                Answer::Ambiguous(candidates),
                Answer::Plural(keys(&["left", "right"])),
                Answer::Retired,
                Answer::Unknown,
            ]
        );
    }
}

#[test]
fn a_name_whose_owners_the_operation_does_not_read_refuses_the_edit_only_when_ambiguous() {
    for world in homes() {
        let [body, tool] = authored(&world, "before-owners");
        world.publish(4741);
        split(&world, "before-owners", tool);
        let alone = |held| ReadPlan {
            through: Through::MembersAlone,
            ..admitted(held)
        };
        // Without a choice to refuse, no owner is read.
        let seen =
            world.published_reading(4742, alone(vec![(body, NameSelection::AllDescendants)]));
        assert_eq!(seen.answers, [Answer::Plural(keys(&["left", "right"]))]);
        // Choosing refuses at the owner relation the operation never declared.
        let refused = world.refused_reading(4743, alone(vec![(body, NameSelection::Exact)]));
        assert!(
            matches!(
                &refused[..],
                [Answer::Refused(
                    WorthQueryDecisionNameDenial::UndeclaredDecisionTarget(_)
                )]
            ),
            "{refused:?}"
        );
    }
}

#[test]
fn a_name_past_the_operations_work_budget_refuses_the_edit_at_either_basis() {
    for world in homes() {
        let [body, _] = authored(&world, "before-work");
        world.edit_member("body", 500, "before-budget");
        world.publish(4751);
        for (value, plan) in [
            (4752, predecessor(&[body])),
            (4753, admitted(vec![(body, NameSelection::Exact)])),
        ] {
            let briefly = ReadPlan {
                through: Through::Briefly,
                ..plan.clone()
            };
            assert_eq!(
                world.refused_reading(value, briefly),
                [Answer::Refused(
                    WorthQueryDecisionNameDenial::WorkBudgetExceeded
                )]
            );
            // The same read with the work it needs is published.
            let seen = world.published_reading(value + 10, plan);
            assert_eq!(seen.answers, [exact("body", 500)]);
        }
        // Once the budget is spent, a name the predecessor never recorded is
        // refused before the index is probed for it, not answered unfunded.
        world.committed("before-later", candidate::created("later", "before-later"));
        let later = world.names("before-later", &["later"], 0)[0];
        let briefly = ReadPlan {
            through: Through::Briefly,
            ..predecessor(&[body, later])
        };
        let past = Answer::Refused(WorthQueryDecisionNameDenial::WorkBudgetExceeded);
        assert_eq!(world.refused_reading(4754, briefly), [past.clone(), past]);
    }
}
