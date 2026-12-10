//! C2, target-branch merge write authority: a source commit that files a
//! sealed item into a folder a viewer is granted (an authorization-bearing
//! edge that would disclose it), or reparents it there out of another
//! folder, lands on the target only when the merger holds write authority
//! there over every endpoint the edges touch, as the target holds its
//! grants before the merge: a grant on the destination folder never
//! reaches the item through the very edge being merged. Refused, it lands
//! nothing and the viewer still cannot see the item; landed, the viewer
//! can.

use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::EntityRef;
use worth_query_host::{Ability, Acted, Error, GrantTarget, Home, RamDisk, Resolutions, Run, MAIN};

use super::super::governed_home::{
    self, administer, administrator, allow, enter, Edit, FiledIn, Folder, Gov, Item, SetClock,
    OPEN, SEALED, START,
};
use super::super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new(
    "a_merged_authorization_edge_needs_target_write_authority",
    24,
    1,
);

#[test]
fn a_merged_authorization_edge_needs_target_write_authority() {
    run_matrix(&MATRIX, |seed, _, trace| file(seed, trace));
}

/// What the merger is explicitly granted on the target beyond its open
/// scope.
#[derive(Clone, Copy, Debug)]
enum Granted {
    Nothing,
    /// Write on the destination folder, which covers what is filed in it.
    Folder,
    /// Write on the item alone.
    Item,
    /// Write on the item and the destination folder.
    ItemAndFolder,
    /// Write on the whole sealed scope: every folder and the item.
    Sealed,
}

impl Granted {
    const ALL: [Self; 5] = [
        Self::Nothing,
        Self::Folder,
        Self::Item,
        Self::ItemAndFolder,
        Self::Sealed,
    ];

    /// Whether the merger may write, on the target before the merge, the
    /// item, the destination folder and (when reparenting) the folder the
    /// item leaves.
    fn covers_every_endpoint(self, reparent: bool) -> bool {
        let (item, destination, left) = match self {
            Self::Nothing => (false, false, false),
            Self::Folder => (false, true, false),
            Self::Item => (true, false, false),
            Self::ItemAndFolder => (true, true, false),
            Self::Sealed => (true, true, true),
        };
        item && destination && (left || !reparent)
    }
}

fn file(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let reparent = rng.chance(1, 2);
    let granted = Granted::ALL[rng.index(Granted::ALL.len())];
    trace.op(
        0,
        format!("reparent {reparent}, merger granted {granted:?}"),
    );
    let home = governed_home::open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
    let admin = administrator(&home, MAIN);
    let admin_session = home.session(admin).expect("a session opens");
    let ((public, sealed_folder, item), _) = admin_session
        .act::<Edit, _>(Run::Fresh, admin_session.principal(), None, |w| {
            // Edges never cross scopes: the whole filing lives in one.
            let public = w.in_scope(SEALED).insert(Folder { label: 1 })?;
            let sealed_folder = w.in_scope(SEALED).insert(Folder { label: 2 })?;
            let item = w.in_scope(SEALED).insert(Item { amount: 9, cost: 9 })?;
            if reparent {
                w.relate::<FiledIn>(item, sealed_folder)?;
            }
            Ok((public, sealed_folder, item))
        })
        .and_then(Acted::executed)
        .expect("the world lands");
    let viewer = governed_home::register(&home, "viewer");
    enter(&home, viewer, MAIN);
    allow(
        &home,
        "viewer folder",
        viewer,
        &[Ability::Read],
        GrantTarget::Entity(public.id()),
    );
    let merger = merger(&home, granted, (item, public));
    let feature = admin_session.branches().create("feature").expect("forks");
    administer(&home, admin, feature);
    enter(&home, merger, feature);
    let on_feature = home.session(admin).expect("a session opens");
    on_feature.branches().switch(feature).expect("switches");
    on_feature
        .act::<Edit, _>(Run::Fresh, on_feature.principal(), None, |w| {
            if reparent {
                w.unrelate::<FiledIn>(item, sealed_folder)?;
            }
            w.relate::<FiledIn>(item, public)
        })
        .and_then(Acted::executed)
        .expect("the source files the item");
    let viewer = home.session(viewer).expect("a session opens");
    assert!(
        !viewer.pin().expect("pins").exists(item).expect("reads"),
        "the viewer cannot see the sealed item yet"
    );
    let merger = home.session(merger).expect("a session opens");
    let head = merger.pin().expect("pins").commit();
    let merged = merger
        .branches()
        .merge_branch(feature, &Resolutions::new(), None, None);
    trace.note(format!(
        "{:?}",
        merged.as_ref().map(drop).map_err(|error| error.spec().code)
    ));
    let may_write_every_endpoint = granted.covers_every_endpoint(reparent);
    let landed = merged.is_ok();
    assert_eq!(
        landed, may_write_every_endpoint,
        "{granted:?} reparent={reparent}: {merged:?}"
    );
    if landed {
        assert!(
            viewer.pin().expect("pins").exists(item).expect("reads"),
            "the landed edge discloses the item"
        );
        return;
    }
    assert!(matches!(merged, Err(Error::Authz(_))), "{merged:?}");
    assert_eq!(
        merger.pin().expect("pins").commit(),
        head,
        "a refused merge lands nothing"
    );
    assert!(
        !viewer.pin().expect("pins").exists(item).expect("reads"),
        "nothing of the refused edge discloses"
    );
    let admin_view = home.session(admin).expect("a session opens");
    admin_view.branches().switch(MAIN).expect("switches");
    let filed = admin_view
        .pin()
        .expect("pins")
        .walk::<FiledIn>(item.id(), worth_query_host::WalkDirection::Out);
    let filed: Vec<_> = (filed.expect("walks").into_iter())
        .filter_map(|(depth, to)| (depth == 1).then_some(to))
        .collect();
    let expected = if reparent {
        vec![sealed_folder.id()]
    } else {
        Vec::new()
    };
    assert_eq!(filed, expected, "the target keeps its filing");
}

/// The merger: merge on the target, read and write on the open scope, and
/// what `granted` adds on the sealed side.
fn merger(
    home: &Home<Gov>,
    granted: Granted,
    (item, folder): (EntityRef<Item>, EntityRef<Folder>),
) -> worth_query_host::EntityId {
    let merger = governed_home::register(home, "merger");
    enter(home, merger, MAIN);
    let rows = [Ability::Read, Ability::Write];
    allow(home, "merger open", merger, &rows, GrantTarget::Scope(OPEN));
    let on_item = || {
        allow(
            home,
            "merger item",
            merger,
            &rows,
            GrantTarget::Entity(item.id()),
        )
    };
    let on_folder = || {
        allow(
            home,
            "merger folder",
            merger,
            &rows,
            GrantTarget::Entity(folder.id()),
        )
    };
    match granted {
        Granted::Nothing => {}
        Granted::Folder => on_folder(),
        Granted::Item => on_item(),
        Granted::ItemAndFolder => {
            on_item();
            on_folder();
        }
        Granted::Sealed => allow(
            home,
            "merger sealed",
            merger,
            &rows,
            GrantTarget::Scope(SEALED),
        ),
    }
    merger
}
