//! A pin of a past commit rebuilds its derived graph, and a formula kept
//! outside its row is read from its blob to do so. While that blob cannot be
//! read the formula's inputs are unknown. Once it can, the same pin explains
//! the formula both ways as a pin opened after the recovery does, and a
//! reader refused the formula is answered alike throughout.

use std::fmt::Debug;
use std::path::Path;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::{BoundedString, EntityRef};
use worth_query_host::{Error, Home, PinnedSnapshot, Session};
use worth_query_open::DirectoryMode;
use worth_query_ops::{CausalBudget, DerivedCauseTree};

use super::cold_formula_sibling_writes::{edit, Quote, QuoteOp, Quotes, BLANKS, CLERK, ROWS_ALONE};
use super::directory_open::in_directory;
use super::fixture::{config, principal, OWNER};

const BUDGET: CausalBudget = CausalBudget {
    max_depth: 4,
    max_nodes: 8,
};

type Pin = PinnedSnapshot<Quotes>;
type Cells = Vec<(
    worth_query_decl::EntityId,
    worth_query_decl::lowering::FieldId,
)>;
type Tree = DerivedCauseTree<worth_query_decl::lowering::FieldId>;

fn affected(pin: &Pin, row: EntityRef<Quote>) -> Result<Cells, Error> {
    Ok(pin.impact(row, Quote::BASE, BUDGET)?.derived)
}

fn causes(pin: &Pin, row: EntityRef<Quote>) -> Result<Option<Tree>, Error> {
    pin.why_derived(row, Quote::TOTAL, BUDGET)
}

/// Runs `outage` while no stored blob can be read.
fn unreadable<T>(home: &Path, outage: impl FnOnce() -> T) -> T {
    let (segments, aside) = (home.join("blobs/segments"), home.join("aside"));
    std::fs::rename(&segments, &aside).unwrap();
    let done = outage();
    std::fs::rename(&aside, &segments).unwrap();
    done
}

struct World {
    home: Home<Quotes>,
    owner: Session<Quotes>,
    clerk: Session<Quotes>,
    past: worth_query_host::CommitId,
    row: EntityRef<Quote>,
}

/// A quote whose total is a long formula over its base, at a commit that is
/// no longer the head of the home reopened cold.
fn world(path: &Path) -> World {
    let open =
        |mode| worth_query_open::HomeBuilder::<Quotes>::directory(path, mode, config()).open();
    let home = open(DirectoryMode::CreateOnly).unwrap().0;
    let owner = principal(&home, "engineer", OWNER);
    let clerk = principal(
        &home,
        "clerk",
        &[CLERK, &[worth_query_decl::Ability::Merge]].concat(),
    );
    let session = home.session(owner).unwrap();
    let row = edit(
        &session,
        QuoteOp::InsertTotalBlanks {
            name: BoundedString::new("bracket").unwrap(),
            base: 40,
            blanks: BLANKS as u32,
            margin: BoundedString::new("=1").unwrap(),
            total: BoundedString::new("=base + 1").unwrap(),
        },
    )
    .unwrap()
    .unwrap();
    let past = session.pin().unwrap().commit();
    edit(&session, QuoteOp::SetBase { row, base: 41 }).unwrap();
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(DirectoryMode::ExistingOnly).unwrap().0;
    let [owner, clerk] = [owner, clerk].map(|who| home.session(who).unwrap());
    World {
        home,
        owner,
        clerk,
        past,
        row,
    }
}

/// Asks `first` of a pin while the formula's blob is unreadable, then both
/// questions of the same pin once it reads again.
fn recovers<T: PartialEq + Debug>(
    name: &str,
    first: impl Fn(&Pin, EntityRef<Quote>) -> Result<T, Error>,
) {
    in_directory(name, |path| {
        let world = world(path);
        let row = world.row;
        let pin = |session: &Session<Quotes>| {
            session
                .pin_at(worth_query_host::PinTarget::Commit(world.past))
                .unwrap()
        };
        let (kept, refused) = (pin(&world.owner), pin(&world.clerk));
        let both = |pin: &Pin| (affected(pin, row).unwrap(), causes(pin, row).unwrap());

        let (during, unlearned) = unreadable(path, || (first(&kept, row), both(&refused)));
        let fresh = pin(&world.owner);
        let whole = both(&fresh);
        assert_eq!(whole.0, [(row.id(), Quote::TOTAL.id())]);
        let edges = &whole.1.as_ref().unwrap().edges;
        assert!(edges
            .iter()
            .any(|edge| edge.1 == (row.id(), Quote::BASE.id())));
        let complete = first(&fresh, row).unwrap();
        assert!(
            during.map_or(true, |answer| answer != complete),
            "no outage"
        );
        assert_eq!(both(&kept), whole, "the pin still answers from the outage");

        // The whole graph is kept then: asking again reads no blob.
        let before = worth_query_ops::OpsHome::new(&world.home).media_counters();
        assert_eq!(both(&kept), whole);
        let read = worth_query_ops::OpsHome::new(&world.home)
            .media_counters()
            .since(&before)
            .read_bytes;
        assert!(read < ROWS_ALONE, "the graph was opened again: {read}");

        assert_eq!(unlearned, (Vec::new(), None));
        assert_eq!(both(&refused), unlearned);
    });
}

#[test]
fn a_pin_asked_for_impact_while_a_formula_was_unreadable_explains_it_once_it_reads() {
    recovers("formula-impact", affected);
}

#[test]
fn a_pin_asked_for_causes_while_a_formula_was_unreadable_explains_it_once_it_reads() {
    recovers("formula-causes", causes);
}

#[test]
fn hidden_formula_disclosure_survives_a_blob_outage_in_commit_and_preview() {
    in_directory("formula-disclosure", |path| {
        let w = world(path);
        let branches = w.owner.branches();
        let source = branches.create("change").unwrap();
        branches.switch(source).unwrap();
        edit(
            &w.owner,
            QuoteOp::SetBase {
                row: w.row,
                base: 42,
            },
        )
        .unwrap();
        branches.switch(worth_query_host::MAIN).unwrap();
        edit(
            &w.owner,
            QuoteOp::SetName {
                row: w.row,
                name: BoundedString::new("changed").unwrap(),
            },
        )
        .unwrap();

        let attempt = || {
            let commit = edit(
                &w.clerk,
                QuoteOp::SetBase {
                    row: w.row,
                    base: 43,
                },
            );
            let preview = w
                .clerk
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(source))
                .map(|review| review.conflicts().is_empty());
            (commit, preview)
        };
        let during = unreadable(path, || {
            let result = attempt();
            let owner = edit(
                &w.owner,
                QuoteOp::SetBase {
                    row: w.row,
                    base: 43,
                },
            );
            assert!(
                matches!(owner, Err(ref e) if e.code().starts_with("STORE_")),
                "{owner:?}"
            );
            result
        });
        assert!(
            matches!(&during.0, Err(e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{during:?}"
        );
        assert!(during.1.unwrap());
        assert!(w
            .clerk
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap()
            .conflicts()
            .is_empty());
        edit(
            &w.clerk,
            QuoteOp::SetBase {
                row: w.row,
                base: 43,
            },
        )
        .unwrap();
    });
}
