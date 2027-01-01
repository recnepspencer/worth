//! What a saved answer was computed from explains the field it is shown in,
//! for as long as its own reads stand.
use crate::suite::fixture::{
    config, entrant, grant, part, principal, Drafted, Part, Released, EDITED_ELSEWHERE, EDITOR,
    VIEWER,
};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::lowering::{Declares, NoRefusal, Producer, WorthProducer, WorthRecipe};
use worth_query_decl::{
    lowering::Uses, worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthBinaryValue,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{
    Confined, Demanded, Draft, Error, GrantTarget, Home, PinnedSnapshot, Session,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::CausalBudget;
use worth_query_ops::PinnedSnapshotOpsExt;

/// The part an answer is shown on, and the parts it adds up.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = on, name = "ledger.shown")]
pub struct Shown {
    on: EntityRef<Part>,
    of: Vec<EntityRef<Part>>,
    /// Whether their costs are added too.
    costs: bool,
    /// The part that adds them up first, and is asked for its sum.
    through: Option<EntityRef<Part>>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.shown_x", question = Shown, publishes = Part::X, output = u64, reads(Part::X, Part::COST), uses(ShownY), memo = none)]
pub struct ShownX;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.shown_y", question = Shown, publishes = Part::Y, output = u64, reads(Part::X, Part::COST), uses(ShownY), memo = none)]
pub struct ShownY;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.shown_cost", question = Shown, publishes = Part::COST, output = u64, reads(Part::X, Part::COST), uses(ShownY), memo = none)]
pub struct ShownCost;

/// The same sum, shown nowhere.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "ledger.kept_back", question = Shown, output = u64, reads(Part::X, Part::COST), uses(ShownY), memo = none)]
pub struct KeptBack;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "ledger.op")]
#[repr(u8)]
pub enum LedgerOp {
    InsertParts { count: i64 } = 1,
    SetX { part: EntityRef<Part>, x: i64 } = 2,
    SetY { part: EntityRef<Part>, y: i64 } = 3,
}

pub type Edit = EditLedger;
#[worth_query_host::action(name = "ledger.edit", writes(Part))]
pub fn edit_ledger(
    d: &mut Draft<'_, Ledger, Edit>,
    op: LedgerOp,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Part>, 65536>, Error> {
    let mut out = Vec::new();
    match op {
        LedgerOp::InsertParts { count } => {
            for i in 0..count {
                out.push(d.insert(part(&format!("p{i}"), i, 0))?);
            }
        }
        LedgerOp::SetX { part, x } => d.set(part, Part::X, x)?,
        LedgerOp::SetY { part, y } => d.set(part, Part::Y, y)?,
    }
    Ok(worth_query_decl::BoundedVec::new(out)?)
}

worth_program! {
    pub struct Ledger;
    name: "ledger",


    declare: [Part, Edit, Drafted, Released, ShownX, ShownY, ShownCost, KeptBack],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn sum<W: WorthProducer<Refusal = NoRefusal> + Uses<ShownY>>(
    c: &Confined<'_, Ledger, W>,
    asked: &Shown,
) -> Result<u64, Demanded<NoRefusal>> {
    if let Some(on) = asked.through {
        let through = Shown {
            on,
            through: None,
            ..asked.clone()
        };
        return Ok(crate::suite::fixture::answered(c.ask::<ShownY>(&through)?));
    }
    let mut sum = 0;
    for part in &asked.of {
        sum += c.field(*part, Part::X)?.present().unwrap_or_default();
        if asked.costs {
            sum += c.field(*part, Part::COST)?.present().unwrap_or_default();
        }
    }
    Ok(sum as u64)
}

fn open(disk: &RamDisk) -> Home<Ledger> {
    worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), config())
        .bind_recipe::<ShownX>(sum)
        .bind_recipe::<ShownY>(sum)
        .bind_recipe::<ShownCost>(sum)
        .bind_recipe::<KeptBack>(sum)
        .open()
        .unwrap()
        .0
}

fn editor_home() -> (Home<Ledger>, Session<Ledger>) {
    let home = open(&RamDisk::new());
    let editor = principal(&home, "editor", EDITOR);
    for scope in EDITED_ELSEWHERE {
        let label = format!("editor@{}", scope.get());
        grant(&home, (&label, editor), EDITOR, GrantTarget::Scope(scope));
    }
    let session = home.session(editor).unwrap();
    (home, session)
}

fn edit(session: &Session<Ledger>, op: LedgerOp) -> Vec<EntityRef<Part>> {
    let acted = session.act(Edit { op });
    acted.unwrap().into_iter().collect()
}

fn parts(session: &Session<Ledger>, count: i64) -> Vec<EntityRef<Part>> {
    edit(session, LedgerOp::InsertParts { count })
}

/// The sum of `of`, shown on `on`.
fn shown(on: EntityRef<Part>, of: &[EntityRef<Part>]) -> Shown {
    Shown {
        on,
        of: of.to_vec(),
        costs: false,
        through: None,
    }
}

fn save<W>(home: &Home<Ledger>, pin: &PinnedSnapshot<Ledger>, asked: Shown) -> u64
where
    Ledger: Declares<Producer, W>,
    W: WorthRecipe<Question = Shown, Output = u64, Refusal = NoRefusal>,
{
    home.save::<W>(pin, asked).unwrap()
}

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 3,
    max_nodes: 10,
};

#[test]
fn persisted_causes_survive_reopen_without_execution() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let ids = parts(&editor, 4);
    let (source, mid, end, far) = (ids[0], ids[1], ids[2], ids[3]);
    let authored = editor.pin().unwrap().commit();
    edit(&editor, LedgerOp::SetY { part: far, y: 12 });
    let pin = editor.pin().unwrap();
    assert_ne!(authored, pin.commit());
    let asked = Shown {
        through: Some(mid),
        ..shown(end, &[source])
    };
    assert_eq!(save::<ShownY>(&home, &pin, asked), 0);
    let inspect = |pin: &PinnedSnapshot<Ledger>| {
        let forward = pin.impact(source, Part::X, BUDGET).unwrap();
        let back = pin.why_derived(end, Part::Y, BUDGET).unwrap();
        assert_eq!(
            forward.derived,
            [(mid.id(), Part::Y.id()), (end.id(), Part::Y.id())]
        );
        assert!(!forward.truncated);
        let short = pin
            .impact(
                source,
                Part::X,
                CausalBudget {
                    max_depth: 1,
                    ..BUDGET
                },
            )
            .unwrap();
        assert_eq!(short.derived, [(mid.id(), Part::Y.id())]);
        assert!(short.truncated);
        assert!(pin.impact(far, Part::X, BUDGET).unwrap().derived.is_empty());
        assert!(pin
            .impact(source, Part::Y, BUDGET)
            .unwrap()
            .derived
            .is_empty());
        let tree = back.unwrap();
        let middle = (mid.id(), Part::Y.id());
        let input = (source.id(), Part::X.id());
        assert_eq!(
            tree.edges,
            [((end.id(), Part::Y.id()), middle), (middle, input)]
        );
        assert_eq!(tree.commits, [(input, authored)]);
        (forward, tree)
    };
    let before = inspect(&pin);
    drop((pin, editor));
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    let again = runs::<_, ShownY, _>(&home, &pin, || inspect(&pin));
    assert_eq!(again, (before, 0));
}

#[test]
fn persisted_causes_hide_supplier_inaccessible_subjects_inputs_and_cutoffs() {
    let world = |hidden: bool| {
        let (home, editor) = editor_home();
        let supplier = entrant(&home, "supplier");
        let ids = parts(&editor, 3);
        let (source, shown_on, secret) = (ids[0], ids[1], ids[2]);
        for (name, id) in [("input", source), ("output", shown_on)] {
            grant(
                &home,
                (name, supplier),
                VIEWER,
                GrantTarget::Entity(id.id()),
            );
        }
        let pin = home.session(supplier).unwrap().pin().unwrap();
        let rows = [source, secret];
        let (seen, costs) = (&rows[..if hidden { 2 } else { 1 }], hidden);
        // A withheld row or field adds nothing.
        let visible = Shown {
            costs,
            ..shown(shown_on, seen)
        };
        assert_eq!(save::<ShownY>(&home, &pin, visible), 0);
        if hidden {
            save::<ShownY>(&home, &pin, shown(secret, &rows));
            save::<ShownCost>(&home, &pin, shown(shown_on, &rows));
            save::<ShownX>(&home, &editor.pin().unwrap(), shown(shown_on, &rows));
        }
        let one = CausalBudget {
            max_nodes: 1,
            ..BUDGET
        };
        let forward = pin.impact(source, Part::X, one).unwrap();
        assert_eq!(
            pin.impact_many(
                &[(source.id(), Part::X.id()), (secret.id(), Part::X.id())],
                one
            )
            .unwrap(),
            [forward.clone(), pin.impact(secret, Part::X, one).unwrap()]
        );
        let back = pin.why_derived(shown_on, Part::Y, one).unwrap().unwrap();
        assert_eq!(forward.derived, [(shown_on.id(), Part::Y.id())]);
        assert!(!forward.truncated && !back.truncated);
        assert_eq!(back.edges, [(back.root, (source.id(), Part::X.id()))]);
        assert!(back.commits.is_empty(), "no branch account access");
        assert!(pin
            .why_derived(shown_on, Part::COST, one)
            .unwrap()
            .is_none());
        assert!(pin.why_derived(secret, Part::Y, one).unwrap().is_none());
        assert!(pin.impact(secret, Part::X, one).unwrap().derived.is_empty());
        (forward, back)
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn causal_stored_reads_do_not_consume_memos_named_for_the_same_field() {
    let (home, s) = editor_home();
    let ids = parts(&s, 2);
    let (p, q) = (ids[0], ids[1]);
    let pin = s.pin().unwrap();
    save::<ShownY>(&home, &pin, shown(p, &[p]));
    save::<ShownX>(&home, &pin, shown(p, &[q]));
    assert_eq!(
        pin.impact(q, Part::X, BUDGET).unwrap().derived,
        [(p.id(), Part::X.id())]
    );
    assert!(pin.impact(p, Part::Y, BUDGET).unwrap().derived.is_empty());
    let tree = pin.why_derived(p, Part::Y, BUDGET).unwrap().unwrap();
    assert!(tree.edges.iter().all(|(_, input)| input.0 == p.id()));
    assert!(tree
        .commits
        .contains(&((p.id(), Part::X.id()), pin.commit())));
}

#[test]
fn a_resident_answer_is_charged_for_the_inputs_it_can_explain() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 4);
    let pin = editor.pin().unwrap();
    let units = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .read_units
    };
    let start = units();
    pin.once::<KeptBack>(shown(ids[0], &ids)).unwrap();
    let kept_back = units();
    pin.once::<ShownY>(shown(ids[0], &ids)).unwrap();
    let (unnamed, named) = (kept_back - start, units() - kept_back);
    // Four inputs, two to a unit.
    assert_eq!(named, unnamed + 2);
}

#[test]
fn a_saved_answer_explains_only_while_its_own_rows_stand() {
    let (home, editor) = editor_home();
    let ids = parts(&editor, 3);
    let (source, shown_on, far) = (ids[0], ids[1], ids[2]);
    let pin = editor.pin().unwrap();
    save::<ShownY>(&home, &pin, shown(shown_on, &[source]));
    let derived =
        |pin: &PinnedSnapshot<Ledger>| pin.impact(source, Part::X, BUDGET).unwrap().derived;
    let set = |id, x| {
        edit(&editor, LedgerOp::SetX { part: id, x });
        editor.pin().unwrap()
    };
    let named = [(shown_on.id(), Part::Y.id())];
    assert_eq!(derived(&pin), named);
    assert_eq!(derived(&set(far, 70)), named);
    assert!(derived(&set(source, 71)).is_empty());
    assert_eq!(derived(&pin), named);
}

#[test]
fn batched_impact_visits_only_matching_postings_once_in_request_order() {
    let (home, s) = editor_home();
    let ids = parts(&s, 66);
    let pin = s.pin().unwrap();
    for pair in ids.as_chunks::<2>().0 {
        save::<ShownY>(&home, &pin, shown(pair[1], &pair[..1]));
    }
    let visits = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .causal_memos
    };
    let seeds = [64, 0, 1, 64];
    let start = visits();
    let reports = pin
        .impact_many(&seeds.map(|i| (ids[i].id(), Part::X.id())), BUDGET)
        .unwrap();
    assert_eq!(visits() - start, 2);
    assert_eq!(reports[0].derived, [(ids[65].id(), Part::Y.id())]);
    assert!(reports[2].derived.is_empty());
    for (i, report) in seeds.into_iter().zip(reports) {
        assert_eq!(report, pin.impact(ids[i], Part::X, BUDGET).unwrap());
    }
    let start = visits();
    assert!(pin.why_derived(ids[1], Part::Y, BUDGET).unwrap().is_some());
    assert_eq!(visits() - start, 1);
}
