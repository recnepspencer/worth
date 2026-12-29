//! A producer may read the name a merge keeps. A landing gives that name
//! only once the rows have settled, and the producer then runs once more.

use super::super::fixture::unbounded_work;
use super::*;
use std::sync::{Arc, OnceLock};
use worth_authz::{RebacPolicy, RelationKind};
use worth_home::{ForkNote, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    DurabilityPolicy, EntityName, NameSelection, NamingScheme, ResolvedName, Unproduced,
};

const NAMES: u32 = 41;
const VIA: u32 = 41;
const OWNER: SchemaAspectId = SchemaAspectId::new(41);
const SEEN: SchemaAspectId = SchemaAspectId::new(42);
const ELSEWHERE: ScopeKey = ScopeKey::__from_raw_storage(19);

/// The names the two lines were born with.
type Born = Arc<OnceLock<[EntityName; 2]>>;

#[derive(Clone, Copy, Debug)]
enum Reader {
    /// Each line reads its own name.
    Line,
    /// The order resolves both names the lines were born with.
    Order,
}

fn key(text: &str) -> InlineBytes {
    InlineBytes::try_new(text.as_bytes()).unwrap()
}

/// What each order emits in each state its `SECOND` field can have.
fn lines() -> DerivedDecl {
    DerivedDecl::tracked(OUTPUT, |r, order| {
        let state = r.get(order, SECOND)?.map(|state| state.to_vec());
        let state = match state.as_deref() {
            Some([Value::UInt(state)]) => *state,
            _ => return Ok(DerivedOutput::Absent),
        };
        let made: &[&str] = match state {
            0 => &["kept", "gone"],
            1 | 2 => &["kept"],
            3 | 4 => &["moved"],
            _ => &[],
        };
        for line in made {
            let fields = vec![
                (OWNER, vec![Value::Entity(order)]),
                (FIELD, vec![Value::UInt(8)]),
            ];
            r.emit(LINE, key(line), fields)?;
            match state {
                0 => r.emit_birth(LINE, key(line), NAMES, key(line))?,
                1 | 3 => {
                    r.emit_merge_keeping(LINE, key(line), key("kept"), [key("gone")].into())?;
                }
                _ => {}
            }
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(state)]))
    })
    .emits(LINE)
    .disclosed_emission(LINE, OWNER)
}

fn seen(found: bool) -> Result<DerivedOutput, Unproduced> {
    Ok(DerivedOutput::Inline(vec![Value::Bool(found)]))
}

fn schema(reader: Reader, staged: bool, born: Born) -> Schema {
    let (table, mut look) = match reader {
        Reader::Line => {
            let look = DerivedDecl::tracked(SEEN, |r, line| seen(r.name_of(line)?.is_some()));
            (LINE, look)
        }
        Reader::Order => {
            let look = DerivedDecl::tracked(SEEN, move |r, order| {
                // Any change to the order reads the names again.
                if r.get(order, SECOND)?.is_none() {
                    return Ok(DerivedOutput::Absent);
                }
                let mut held = Vec::new();
                for &name in born.get().into_iter().flatten() {
                    held.push(r.resolve(name, NameSelection::AllDescendants)?);
                }
                let one =
                    matches!(held[..], [ResolvedName::Exact(a), ResolvedName::Exact(b)] if a == b);
                seen(one)
            });
            (ORDER, look)
        }
    };
    if staged {
        look = look.reads_indexes();
    }
    let one = GraphLaw::Cardinality {
        max_out: Some(1),
        max_in: None,
    };
    builder()
        .naming(NamingScheme::new(NAMES))
        .aspect(AspectDecl::field(OWNER, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(SEEN, table, FieldPolicy::Open))
        .relation(RelationDecl::new(VIA, LINE, ORDER).laws(&[one, GraphLaw::SamePartition]))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(VIA)))
        .disclosed_with(LINE, ORDER, VIA)
        .derived(lines())
        .derived(look)
        .build()
        .unwrap()
}

struct World {
    home: Home,
    order: EntityId,
    born: [EntityName; 2],
}

fn world(reader: Reader, staged: bool) -> World {
    let born = Born::default();
    let home = open(
        &RamDisk::new(),
        schema(reader, staged, born.clone()),
        &clock(),
    );
    admit(&home, principal(1), SCOPE, &[Ability::Read]);
    admit(&home, principal(1), ELSEWHERE, &[Ability::Read]);
    let made = home.act(MAIN, |tx| {
        let order = tx.create_owner(ORDER, SCOPE)?;
        tx.put(order, SECOND, vec![Value::UInt(0)])?;
        Ok(order)
    });
    let order = made.unwrap().0;
    let view = home.view(MAIN, principal(1), None).unwrap();
    let lines = view.entities(LINE, None).unwrap();
    let names: Vec<_> = (lines.iter())
        .map(|&line| view.name_of(line).unwrap().unwrap())
        .collect();
    let names = names.try_into().unwrap();
    born.set(names).unwrap();
    World {
        home,
        order,
        born: names,
    }
}

impl World {
    fn draft(&self, branch: BranchId, states: &[u64]) {
        for &state in states {
            let put = |tx: &mut worth_relational::Tx| {
                tx.put(self.order, SECOND, vec![Value::UInt(state)])
            };
            self.home.act(branch, put).unwrap();
        }
    }

    /// Moves the order on main, so a landing cannot just repeat the draft.
    fn diverge(&self, moved: bool) {
        let to = if moved { ELSEWHERE } else { SCOPE };
        let act = self.home.act(MAIN, |tx| {
            tx.create_owner(ORDER, SCOPE)?;
            tx.move_scope(self.order, to)
        });
        act.unwrap();
    }

    /// One line holds both names, or none does once the draft dropped it. A
    /// reader shows the settled names.
    fn check(&self, reader: Reader, states: &[u64]) {
        let view = self.home.view(MAIN, principal(1), None).unwrap();
        let lines = view.entities(LINE, None).unwrap();
        assert_eq!(lines.len(), usize::from(states.last() != Some(&5)));
        for name in self.born {
            let held = view.resolve(name, NameSelection::AllDescendants);
            match (held.unwrap(), &lines[..]) {
                (ResolvedName::Exact(held), _) => assert_eq!([held], lines[..]),
                (ResolvedName::Retired { .. }, []) => {}
                (held, _) => panic!("{held:?}"),
            }
        }
        let mut tx = self.home.begin(MAIN, None).unwrap();
        let readers = match reader {
            Reader::Line => &lines[..],
            Reader::Order => &[self.order],
        };
        for &at in readers {
            let shown = tx.get(at, SEEN).unwrap();
            assert_eq!(shown, Some(vec![Value::Bool(!lines.is_empty())]));
        }
    }
}

/// Every way a draft can leave a kept merge, whoever reads the names.
fn everywhere(land: impl Fn(&World, &[u64], bool)) {
    let drafts: [&[u64]; 6] = [&[1], &[1, 2], &[1, 5], &[3], &[3, 4], &[3, 5]];
    for reader in [Reader::Line, Reader::Order] {
        for staged in [false, true] {
            for states in drafts {
                for moved in [false, true] {
                    let w = world(reader, staged);
                    land(&w, states, moved);
                    w.check(reader, states);
                }
            }
        }
    }
}

#[test]
fn an_adopted_merge_settles_once_whoever_reads_the_name_it_kept() {
    everywhere(|w, states, moved| {
        let gesture = w.home.begin_gesture(MAIN, None).unwrap();
        w.draft(gesture, states);
        w.diverge(moved);
        let landed = w.home.adopt_gesture(gesture, ReplayActor::System, None);
        landed.unwrap();
    });
}

#[test]
fn a_merged_branch_settles_once_whoever_reads_the_name_it_kept() {
    everywhere(|w, states, moved| {
        let fork = (w.home).fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None);
        let fork = fork.unwrap();
        w.draft(fork, states);
        w.diverge(moved);
        let options = MergeOptions::default();
        let preview = w
            .home
            .preview_merge(MAIN, fork, &options.resolutions, &unbounded_work());
        assert!(preview.unwrap().conflicts.is_empty());
        let landed = w.home.merge_branch(MAIN, fork, &options, None);
        landed.unwrap();
    });
}
