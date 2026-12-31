//! The purchase desk and a configurable part assembled through the public facades.
mod occurrences;
mod selections;
use selections::{Fallback, Selected, Selection};
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, Direction, EntityRef, ProducerRefusal,
    ProgramDecl, RebacPolicy, Rights, ScopeKey, Timestamp, Watch, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{
    Acted, CursorKey, Draft, Error, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock,
    RamDisk, RamMedia, Run, Session, Side, SnapshotRead, MAIN,
};
use worth_workshop::{line_ref, order_ref, DraftOrder, LineOf, PoLine, PurchaseOrder, Workshop};

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn purchase_lines_cannot_move_one_side_of_the_link() -> Test {
    let program = ProgramDecl::of::<Workshop>()?;
    program.require_relation_coverage::<PurchaseOrder>(
        Direction::Incoming,
        [Watch::links::<LineOf>()],
    )?;
    program.require_relation_coverage::<PoLine>(Direction::Outgoing, [Watch::links::<LineOf>()])?;
    assert!(program
        .require_relation_coverage::<PurchaseOrder>(Direction::Incoming, [])
        .is_err());
    let disk = RamDisk::new();
    let (home, _) = super::merge_candidates::open(&disk)?;
    let buyer = super::merge_candidates::buyer(&home, "author")?;
    super::merge_candidates::draft(&buyer)?;
    let (line, po) = (line_ref(1, 1), order_ref(1));
    let head = buyer.pin()?.commit();
    let result = buyer.act::<DraftOrder, _>(Run::Fresh, line.id(), None, |d| {
        d.set(line, PoLine::PO, order_ref(2))
    });
    assert!(result.is_err());
    assert_eq!(buyer.pin()?.commit(), head);
    drop((buyer, home));
    disk.crash();
    let (home, report) = super::merge_candidates::open(&disk)?;
    assert!(report.replayed > 0);
    let pin = super::merge_candidates::buyer(&home, "auditor")?.pin()?;
    assert!(pin.edge::<LineOf>(line, po)?);
    assert_eq!(pin.row(line)?.po, po);
    Ok(())
}

#[derive(WorthSchema)]
#[worth(entity = "parts.definition")]
pub struct Definition {
    pub slug: u64,
    #[worth(sensitive)]
    pub private: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "parts.parameter", disclosed_with = Definition)]
pub struct Parameter {
    pub owner: EntityRef<Definition>,
    pub value: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "parts.bundle")]
pub struct Bundle {
    #[worth(public_projection)]
    pub manifest: u64,
    pub internal: u64,
    #[worth(public_projection)]
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "parts.plugin", from = Definition, to = Bundle, max_out = 1, cross_context)]
pub struct Plugin;

/// Claims `S` for the type checker and installs none of it.
pub struct Undeclared<S>(std::marker::PhantomData<S>);
impl<S: worth_query_decl::WorthReadSet> worth_query_decl::WorthReadSet for Undeclared<S> {
    type Permissions = S::Permissions;
    const READS: &'static [worth_query_decl::Read] = &[];
}
impl<Op, S: worth_query_decl::ReadAt<Op>> worth_query_decl::ReadAt<Op> for Undeclared<S> {
    type At = S::At;
}

#[derive(worth_query_decl::WorthReads)]
#[worth(linked(Plugin, Bundle::REVISION))]
pub struct RevisionClaims;
type Revision = Undeclared<RevisionClaims>;

#[derive(worth_query_decl::WorthReads)]
#[worth(linked(Plugin, Bundle::INTERNAL))]
pub struct InternalClaims;
type Internal = Undeclared<InternalClaims>;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "parts.no_geometry")]
pub enum NoGeometry {
    #[worth(say = "secret-reason-A")]
    First,
    #[worth(say = "secret-reason-B")]
    Second,
}

#[derive(WorthProducer)]
#[worth(producer = "parts.geometry", refusal = NoGeometry, subject = Definition, includes(Revision, Internal), output = u64, linked(Plugin, Bundle::MANIFEST), reads(Definition::{PRIVATE, SLUG}))]
pub struct Geometry;

#[derive(WorthAction)]
#[worth(
    action = "parts.configure",
    writes(Definition, Bundle, Parameter, Plugin, Selection)
)]
pub struct Configure {}

worth_program! {
    pub struct Parts;
    name: "parts.shop", entities: [Definition, Parameter, Bundle, Selection],
    producers: [Geometry], actions: [Configure], relations: [Plugin, Selected, Fallback],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn design() -> ScopeKey {
    ScopeKey::named("parts.design")
}
fn catalog() -> ScopeKey {
    ScopeKey::named("parts.catalog")
}

fn open(disk: &RamDisk) -> Result<Home<Parts>, Error> {
    let config = HomeConfig::new(
        HomeId::from_bytes([33; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
        CursorKey::new([23; 32]),
    );
    Ok(Home::<Parts>::builder(RamMedia::new(disk), config)
        .produce::<Geometry>(|reads, id| {
            let slug = reads.field(id, Definition::SLUG)?;
            if slug == 2 {
                return Ok(reads
                    .scoped::<Revision>()
                    .linked_field::<Plugin, _, _>(id, Bundle::REVISION)?
                    .unwrap_or_default());
            }
            if reads.field(id, Definition::PRIVATE)? {
                // Even catching a denied read cannot publish a fallback.
                return Ok(reads
                    .scoped::<Internal>()
                    .linked_field::<Plugin, _, _>(id, Bundle::INTERNAL)
                    .unwrap_or(Some(99))
                    .unwrap_or_default());
            }
            let manifest = reads.linked_field::<Plugin, _, _>(id, Bundle::MANIFEST)?;
            if manifest == Some(0) {
                match slug {
                    3 => return Err(NoGeometry::First.into()),
                    4 => return Err(NoGeometry::Second.into()),
                    5 => {
                        return Ok(reads
                            .scoped::<Internal>()
                            .linked_field::<Plugin, _, _>(id, Bundle::INTERNAL)?
                            .unwrap_or_default())
                    }
                    _ => {}
                }
            }
            Ok(manifest.unwrap_or_default())
        })
        .open()?
        .0)
}

fn member(home: &Home<Parts>, writer: bool) -> Result<Session<Parts>, Error> {
    let name = if writer { "installer" } else { "supplier" };
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    let rights = if writer {
        Rights::of(&Ability::ALL)
    } else {
        Rights::of(&[Ability::Enter, Ability::Read, Ability::ReadSensitive])
    };
    for target in [
        GrantTarget::Branch(MAIN),
        GrantTarget::Scope(design()),
        GrantTarget::Scope(catalog()),
    ] {
        if writer || target != GrantTarget::Scope(catalog()) {
            let key = worth_query_host::grant_named(format!("{name}-{target:?}").as_bytes());
            home.govern(|tx| tx.grant(&Grant::allow(key, who, rights, target)))?;
        }
    }
    home.session(who)
}

fn edit<T>(
    s: &Session<Parts>,
    mut f: impl FnMut(&mut Draft<'_, Parts, Configure>) -> Result<T, Error>,
) -> Result<T, Error> {
    Ok(
        s.act::<Configure, _>(Run::Fresh, s.principal(), None, |d| f(d.in_scope(design())))
            .and_then(Acted::executed)?
            .0,
    )
}

fn definition(s: &Session<Parts>) -> Result<EntityRef<Definition>, Error> {
    edit(s, |d| {
        d.insert(Definition {
            slug: 1,
            private: false,
        })
    })
}

#[test]
fn an_unreleased_target_has_one_refusal_even_when_absent_or_readable_by_the_installer() -> Test {
    for hidden in [None, Some(17), Some(83)] {
        let home = open(&RamDisk::new())?;
        let s = member(&home, true)?;
        let reader = member(&home, false)?;
        let id = definition(&s)?;
        let bundle = edit(&s, |d| {
            hidden
                .map(|internal| {
                    d.in_scope(catalog()).insert(Bundle {
                        manifest: 5,
                        revision: 1,
                        internal,
                    })
                })
                .transpose()
        })?;
        if let Some(target) = bundle {
            assert!(reader.pin()?.row(target).is_err());
            assert_eq!(Some(s.pin()?.row(target)?.internal), hidden);
        }
        let before = s.pin()?.commit();
        let refused = edit(&s, |d| {
            if let Some(target) = bundle {
                d.relate::<Plugin>(id, target)?;
            }
            d.set(id, Definition::PRIVATE, true)
        });
        assert!(
            matches!(refused, Err(Error::ReleaseUnavailable)),
            "{refused:?}"
        );
        assert_eq!(s.pin()?.commit(), before);
        assert_eq!(reader.pin()?.produced::<Geometry>(id)?, Some(0));
    }
    Ok(())
}

#[test]
fn catalog_writers_cannot_distinguish_hidden_design_failures() -> Test {
    let mut answers = Vec::new();
    for (slug, expected) in [
        (3, Some(NoGeometry::First)),
        (4, Some(NoGeometry::Second)),
        (5, None),
    ] {
        let home = open(&RamDisk::new())?;
        let s = member(&home, true)?;
        let who = home
            .govern(|tx| tx.set_principal(b"catalog-editor", true))?
            .0;
        for target in [GrantTarget::Branch(MAIN), GrantTarget::Scope(catalog())] {
            let key =
                worth_query_host::grant_named(format!("catalog-editor-{target:?}").as_bytes());
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    key,
                    who,
                    Rights::of(&[
                        Ability::Enter,
                        Ability::Read,
                        Ability::Write,
                        Ability::Commit,
                    ]),
                    target,
                ))
            })?;
        }
        let writer = home.session(who)?;
        let (id, bundle) = edit(&s, |d| {
            let id = d.insert(Definition {
                slug,
                private: false,
            })?;
            let bundle = d.in_scope(catalog()).insert(Bundle {
                manifest: 1,
                internal: 9,
                revision: 1,
            })?;
            d.relate::<Plugin>(id, bundle)?;
            Ok((id, bundle))
        })?;
        assert!(matches!(writer.pin()?.view(id), Err(Error::NotFound(_))));
        let change =
            |actor: &Session<Parts>, value| edit(actor, |d| d.set(bundle, Bundle::MANIFEST, value));
        change(&writer, 2)?;
        assert_eq!(s.pin()?.produced::<Geometry>(id)?, Some(2));
        let before = s.pin()?.commit();
        let refusal =
            |actor: &Session<Parts>| change(actor, 0).err().ok_or("failed producer committed");
        let hidden = refusal(&writer)?;
        assert!(matches!(hidden, Error::ReleaseUnavailable), "{hidden:?}");
        let answer = format!("{hidden:?} {hidden}");
        assert!(!answer.contains("secret-reason") && !answer.contains("parts.geometry"));
        // Row visibility alone does not disclose the sensitive output.
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"design-read"),
                who,
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(design()),
            ))
        })?;
        writer.pin()?.view(id)?;
        assert!(matches!(
            writer.pin()?.produced::<Geometry>(id),
            Err(Error::Withheld { .. })
        ));
        let withheld = refusal(&writer)?;
        assert_eq!(format!("{withheld:?} {withheld}"), answer);
        answers.push(answer);
        let visible = refusal(&s)?;
        match expected {
            Some(reason) => assert!(
                matches!(&visible, Error::ProducerRefused(refused)
                    if matches!(refused.of::<Geometry>(), Some(Ok(told)) if told == reason)),
                "{visible:?}"
            ),
            None => assert!(matches!(visible, Error::ReleaseUnavailable), "{visible:?}"),
        }
        assert_eq!(s.pin()?.commit(), before);
        assert_eq!(writer.pin()?.row(bundle)?.manifest, 2);
    }
    assert!(answers.windows(2).all(|pair| pair.first() == pair.last()));
    Ok(())
}

#[test]
fn linked_dependencies_follow_retargets_candidates_and_cold_edits() -> Test {
    let disk = RamDisk::new();
    let home = open(&disk)?;
    let s = member(&home, true)?;
    let who = s.principal();
    let id = definition(&s)?;
    let (a, b) = edit(&s, |d| {
        d.in_scope(catalog());
        Ok((
            d.insert(Bundle {
                manifest: 3,
                revision: 1,
                internal: 9,
            })?,
            d.insert(Bundle {
                manifest: 7,
                revision: 1,
                internal: 8,
            })?,
        ))
    })?;
    let output = |s: &Session<Parts>| s.pin()?.produced::<Geometry>(id);
    assert_eq!(output(&s)?, Some(0));
    edit(&s, |d| d.relate::<Plugin>(id, a))?;
    assert_eq!(output(&s)?, Some(3));
    // A different public field on the same target is outside the declaration.
    assert!(matches!(
        edit(&s, |d| d.set(id, Definition::SLUG, 2)),
        Err(Error::ReleaseUnavailable)
    ));
    edit(&s, |d| {
        d.unrelate::<Plugin>(id, a)?;
        d.relate::<Plugin>(id, b)
    })?;
    assert_eq!(output(&s)?, Some(7));
    edit(&s, |d| d.set(b, Bundle::MANIFEST, 11))?;
    assert_eq!(output(&s)?, Some(11));
    let supplier = member(&home, false)?;
    assert!(supplier.pin()?.row(b).is_err());
    assert_eq!(output(&supplier)?, Some(11));
    let grant = worth_query_host::grant_named(b"temporary-catalog");
    let target = GrantTarget::Scope(catalog());
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            grant,
            supplier.principal(),
            Rights::of(&[Ability::Read]),
            target,
        ))
    })?;
    assert_eq!(supplier.pin()?.row(b)?.internal, 8);
    home.govern(|tx| tx.revoke(target, grant))?;
    assert!(supplier.pin()?.row(b).is_err());
    assert_eq!(output(&supplier)?, Some(11));
    drop(supplier);
    let fork = s.branches().create("plugin")?;
    s.branches().switch(fork)?;
    edit(&s, |d| {
        d.unrelate::<Plugin>(id, b)?;
        d.relate::<Plugin>(id, a)
    })?;
    s.branches().switch(MAIN)?;
    edit(&s, |d| d.set(a, Bundle::MANIFEST, 13))?;
    let review = s.branches().review(fork)?;
    assert_eq!(
        review.with_candidate(|p| p.produced::<Geometry>(id))?,
        Some(13)
    );
    assert_eq!(output(&s)?, Some(11));
    s.branches().merge_branch(fork, None, None)?;
    assert_eq!(output(&s)?, Some(13));
    home.checkpoint()?;
    drop((s, home));
    disk.crash();
    let home = open(&disk)?;
    let s = home.session(who)?;
    edit(&s, |d| d.set(a, Bundle::MANIFEST, 23))?;
    assert_eq!(output(&s)?, Some(23));
    edit(&s, |d| d.unrelate::<Plugin>(id, a))?;
    assert_eq!(output(&s)?, Some(0));
    let removal = s.pin()?.commit();
    s.branches().revert_commit(removal)?;
    assert_eq!(output(&s)?, Some(23));
    Ok(())
}
