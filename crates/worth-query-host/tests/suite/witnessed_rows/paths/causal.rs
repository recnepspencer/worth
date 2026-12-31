//! `why_derived` follows a settled row through the keyed children that led
//! to it, up to the root of its producer.
use super::*;
use crate::suite::one_job::SaveOnce;
use std::collections::BTreeSet;
use worth_query_decl::{Ability, EntityId, Rights, ScopeKey};
use worth_query_host::{CausalBudget, Grant, GrantTarget};

const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(0x7001);

/// The paths of `root` at one place, counted for a container that shows them.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "assembly.placed_at")]
pub struct PlacedAt {
    root: EntityRef<Root>,
    at: i64,
    shown_on: EntityRef<Container>,
}

impl WorthQuestion for PlacedAt {
    fn about(&self) -> Option<EntityId> {
        Some(self.shown_on.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "assembly.placed", evaluation = fresh, question = PlacedAt, publishes = Container::SIZE, output = u64, reads(PlacedPath::ROOT))]
pub struct Placed;

pub(super) fn counting(home: HomeBuilder<Assembly>) -> HomeBuilder<Assembly> {
    home.recipe::<Placed>(|reads, asked| {
        let probe = IndexProbe::overlapping_in(asked.root, area(asked.at))?;
        let (rows, _) = reads.settled::<ProjectedAreas>(&probe)?.into_parts();
        Ok(worth_id::usize_to_u64(rows.len()))
    })
}

#[test]
fn an_answer_over_a_three_level_path_names_every_step_that_led_to_it() {
    let home = open(&RamDisk::new(), Arc::default());
    let who = principal(&home, "builder", EDITOR);
    let governance = home.governance();
    let grant = |name: &[u8], to, rights: &[Ability], target| {
        let id = governance.grant_id(name);
        governance
            .grant(&Grant::allow(id, to, Rights::of(rights), target))
            .unwrap();
    };
    let edits = [Ability::Read, Ability::ReadSensitive, Ability::Write];
    grant(b"builder@steps", who, &edits, GrantTarget::Scope(HIDDEN));
    let outsider = principal(&home, "outsider", EDITOR);
    let session = home.session(who).unwrap();
    let ((summary, root, steps), _) = session
        .act::<Edit, _>(Run::Fresh, who, None, |draft| {
            let summary = draft.insert(Container { size: 0 })?;
            let mut container = draft.insert(Container { size: 1 })?;
            let root = draft.insert(Root { container })?;
            let mut steps = Vec::new();
            for offset in [10, 20, 30] {
                let step = draft.in_scope(HIDDEN).insert(Step {
                    container,
                    offset,
                    cost: 1,
                })?;
                container = draft.insert(Container { size: 1 })?;
                draft.relate::<Inner>(step, container)?;
                steps.push(step.id());
            }
            Ok((summary, root, steps))
        })
        .unwrap()
        .executed()
        .unwrap();
    let asked = PlacedAt {
        root,
        at: 60,
        shown_on: summary,
    };
    let explained = |who: EntityId, hits: u64| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let found = home.save::<Placed>(&pin, asked.clone());
        assert_eq!(found.unwrap(), hits);
        let budget = CausalBudget {
            max_depth: 16,
            max_nodes: 128,
        };
        let tree = pin.why_derived(summary, Container::SIZE, budget).unwrap();
        let edges = tree.map(|tree| tree.edges).unwrap_or_default();
        let inputs = edges.into_iter().map(|(_, input)| input);
        inputs.collect::<BTreeSet<_>>()
    };
    let inputs = explained(who, 1);
    for (level, step) in steps.iter().enumerate() {
        let read = (*step, Step::OFFSET.id());
        assert!(inputs.contains(&read), "level {level}: {inputs:?}");
    }
    assert!(inputs.contains(&(root.id(), Root::CONTAINER.id())));
    let seen = explained(outsider, 0);
    assert!(
        seen.iter().all(|(row, _)| !steps.contains(row)),
        "a hidden step was named: {seen:?}"
    );
}
