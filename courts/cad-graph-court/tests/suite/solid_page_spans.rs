//! What a solid commit's checkpoint writes to the page store, read back
//! from the checkpoint's own page graph through the store's links and
//! relational's page framing, apart from any twin home. Every node body
//! the checkpoint after a solid commit adds spans at most two pages: the
//! parts tree leaf and the commit's derived delta, found by the SHA-256
//! reference of the solid each holds, included. A 15 KiB field kept in its
//! row is the control: the leaf holding it spans five pages, so the count
//! sees a value kept in a page.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_query_decl::EntityId;
use worth_query_host::Session;
use worth_relational::{read_body, Pages};
use worth_store::{PageRef, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::encode_column;

use super::large_geometry_spillover::program::{
    feature_name, open, principal, run_action, shell, sweep_solid, text, wrap_cut_solid,
    InsertSinglePart, InsertSweep, InsertWrapCut, Parts, ReviseCut, ReviseSweep, SolidPayload,
    ENGINEER, HOME,
};

/// The frame tag of an overflow chunk page, as relational frames pages.
const CHUNK: u8 = 2;
/// The pages a solid commit's parts tree leaf, or its derived delta, may span.
const SPAN: usize = 2;
/// A field one byte short of a page's worth four times over, kept in its row.
const KEPT: usize = 15 << 10;

/// One body a checkpoint added: the pages it spans and its bytes.
type Body = (usize, Vec<u8>);

/// Every page the checkpoint on `disk` reaches, and each body among them
/// `before` did not reach.
fn added(disk: &RamDisk, before: &BTreeSet<PageRef>) -> (BTreeSet<PageRef>, Vec<Body>) {
    let (store, recovery) = Store::open(RamMedia::new(disk), StoreConfig::new(HOME)).unwrap();
    let nodes = store.pages();
    let mut reached = BTreeSet::new();
    let mut stack = recovery.roots().to_vec();
    while let Some(page) = stack.pop() {
        if reached.insert(page) {
            stack.extend(nodes.children(page).unwrap());
        }
    }
    let pages = Pages::inspection(nodes.clone(), u64::MAX, None);
    let mut bodies = Vec::new();
    for page in reached.difference(before) {
        if nodes.read(*page).unwrap().first() == Some(&CHUNK) {
            continue;
        }
        let (body, links) = read_body(&pages, *page).unwrap();
        let chunks = nodes.children(*page).unwrap().len() - links.len();
        bodies.push((1 + chunks, body));
    }
    (reached, bodies)
}

/// Runs `step` as `engineer` in the home on `disk`, checkpoints and closes
/// it, and answers what the step answered and the bodies it added.
fn step<T>(
    disk: &RamDisk,
    reached: &mut BTreeSet<PageRef>,
    engineer: EntityId,
    step: impl FnOnce(&Session<Parts>) -> T,
) -> (T, Vec<Body>) {
    let home = open(RamMedia::new(disk));
    let done = step(&home.session(engineer).unwrap());
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (now, bodies) = added(disk, reached);
    *reached = now;
    (done, bodies)
}

/// The spans of the bodies holding `bytes`.
fn holding(bodies: &[Body], bytes: &[u8]) -> Vec<usize> {
    let held = |body: &Vec<u8>| body.windows(bytes.len()).any(|at| at == bytes);
    bodies
        .iter()
        .filter(|(_, body)| held(body))
        .map(|(span, _)| *span)
        .collect()
}

/// Checks the bodies a commit deriving `solid` added.
fn bounded(name: &str, bodies: &[Body], solid: &SolidPayload) {
    let encoded = encode_column(solid).unwrap().into_vec();
    let reference: [u8; 32] = Sha256::digest(&encoded).into();
    let referencing = holding(bodies, &reference);
    let widest = bodies.iter().map(|(span, _)| *span).max().unwrap_or(0);
    println!(
        "{name}: {} bodies added, the widest {widest} pages; {} hold the solid's reference, spanning {referencing:?}",
        bodies.len(),
        referencing.len()
    );
    assert!(
        referencing.len() >= 2,
        "{name}: the parts tree leaf and the derived delta both name the solid: {referencing:?}"
    );
    assert!(
        referencing.iter().all(|span| *span <= SPAN),
        "{name}: a body naming the solid spans {referencing:?} pages"
    );
    assert!(widest <= SPAN, "{name}: a body spans {widest} pages");
}

#[test]
fn every_body_a_solid_commit_checkpoints_spans_at_most_two_pages() {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let engineer = principal(&home, "engineer", ENGINEER);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (mut reached, _) = added(&disk, &BTreeSet::new());

    let (cut, bodies) = step(&disk, &mut reached, engineer, |session| {
        run_action(
            session,
            InsertWrapCut {
                name: feature_name("cut"),
                slots: 34,
            },
        )
        .unwrap()
    });
    bounded("wrap cut inserted", &bodies, &wrap_cut_solid(34, 0));
    let (part, bodies) = step(&disk, &mut reached, engineer, |session| {
        run_action(
            session,
            InsertSweep {
                name: text("sweep"),
            },
        )
        .unwrap()
    });
    bounded("sweep inserted", &bodies, &sweep_solid(3, 0));
    let ((), bodies) = step(&disk, &mut reached, engineer, |session| {
        run_action(session, ReviseCut { cut, revision: 1 }).unwrap()
    });
    bounded("wrap cut revised", &bodies, &wrap_cut_solid(34, 1));
    let ((), bodies) = step(&disk, &mut reached, engineer, |session| {
        run_action(
            session,
            ReviseSweep {
                sweep: part,
                revision: 1,
            },
        )
        .unwrap()
    });
    bounded("sweep revised", &bodies, &sweep_solid(3, 1));

    // The control: a field short enough to stay in its row fills its leaf.
    let mesh = shell(KEPT, 15);
    let ((), bodies) = step(&disk, &mut reached, engineer, |session| {
        run_action(
            session,
            InsertSinglePart {
                name: text("bracket"),
                mesh_len: KEPT as u32,
                seed: 15,
            },
        )
        .map(drop)
        .unwrap()
    });
    let kept = holding(&bodies, mesh.get(..64).unwrap());
    println!("a {KEPT} B field kept in its row: bodies holding it span {kept:?} pages");
    assert!(
        !kept.is_empty() && kept.iter().all(|span| *span >= 4),
        "{kept:?}"
    );
}
