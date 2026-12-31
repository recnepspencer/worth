//! Runtime enforcement of per-field write authority (`written_by` / `initial`),
//! subaction isolation, resource availability, principal admission, and
//! platform supply confinement:
//! - `written_by` / `initial` runtime enforcement (forged initial value,
//!   delete+reinsert of a moved guarded field, frozen terminal delete+reinsert,
//!   and `unrelate_identified` on moved guarded relation payload fields);
//! - field-scoped `writes(HomeEntity::FIELD)` updates on `scope = home` rows
//!   and runtime confinement of undeclared sibling fields;
//! - `Draft::subaction` isolation (`in_scope` reset, `requires` on `B`'s subject,
//!   crediting `written_by` to `B`, and poisoning caught failed subactions);
//! - `ProgramDecl::assemble` rejections (composing quorum/fresh-auth subaction,
//!   composing a `basis = reviewed` subaction from a `basis = latest` action,
//!   unlisted or non-writing `written_by` action);
//! - `HomeBuilder::open()` refusing a missing `with` resource before touching media;
//! - `Principal::new` refusing a non-principal table;
//! - `PlatformSupply` (`try_supply`) refusing a forged `ActionDecl` shadowing a
//!   declared action or writing a non-answer entity.

use std::num::NonZeroU8;

use worth_query_decl::lowering::JobRun;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, EvidenceRef, Principal, ProgramDecl,
    QuorumExpr, RebacPolicy, ScopeKey, WorthAction, WorthBinaryValue, WorthEntity, WorthRecipe,
};
use worth_query_host::{Acted, Draft, Error, GrantTarget, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{OpsHome, OpsSessionExt, PlatformSupply};

use super::fixture::{config, grant, principal, EDITED_ELSEWHERE, EDITOR, OWNER};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "authority.period_state")]
#[repr(u8)]
pub enum PeriodState {
    Open = 1,
    Closed = 2,
}

#[derive(WorthEntity)]
#[worth(name = "authority.period", frozen_when(STATE = PeriodState::Closed))]
pub struct Period {
    pub code: u64,
    #[worth(written_by(ClosePeriod), initial = PeriodState::Open)]
    pub state: PeriodState,
}

#[derive(WorthEntity)]
#[worth(name = "authority.ledger_row")]
pub struct LedgerRow {
    pub tag: u64,
    #[worth(written_by(SealLedgerRow), initial = 0)]
    pub sealed: u64,
}

#[derive(WorthEntity)]
#[worth(name = "authority.note")]
pub struct Note {
    pub value: u64,
}

#[derive(WorthRecipe)]
#[worth(name = "authority.score", question = EntityRef<Note>, output = u64, reads(Note::VALUE))]
pub struct Score;

#[derive(WorthEntity)]
#[worth(name = "authority.score_answer", answers = Score)]
pub struct ScoreAnswer {
    pub note: EntityRef<Note>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Score>,
    #[worth(answer = job)]
    pub value: Option<u64>,
}

#[worth_query_host::action(name = "authority.begin_period", writes(Period))]
pub fn begin_period(
    d: &mut Draft<'_, Books, BeginPeriod>,
    code: u64,
    forge_closed: bool,
) -> Result<EntityRef<Period>, Error> {
    let mut row = NewPeriod { code }.build()?;
    if forge_closed {
        row.state = PeriodState::Closed;
    }
    d.insert(row)
}

#[worth_query_host::action(name = "authority.close_period", subject = period, writes(Period::STATE))]
pub fn close_period(
    d: &mut Draft<'_, Books, ClosePeriod>,
    period: EntityRef<Period>,
) -> Result<(), Error> {
    d.set(period, Period::STATE, PeriodState::Closed)
}

#[worth_query_host::action(name = "authority.delete_and_reinsert_period", writes(Period))]
pub fn delete_and_reinsert_period(
    d: &mut Draft<'_, Books, DeleteAndReinsertPeriod>,
    period: EntityRef<Period>,
    reinsert_code: u64,
) -> Result<EntityRef<Period>, Error> {
    d.delete(period)?;
    d.insert(
        NewPeriod {
            code: reinsert_code,
        }
        .build()?,
    )
}

#[worth_query_host::action(name = "authority.seed_ledger_row", writes(LedgerRow))]
pub fn seed_ledger_row(
    d: &mut Draft<'_, Books, SeedLedgerRow>,
    tag: u64,
) -> Result<EntityRef<LedgerRow>, Error> {
    d.insert(LedgerRow { tag, sealed: 0 })
}

#[worth_query_host::action(name = "authority.delete_ledger_row", writes(LedgerRow))]
pub fn delete_ledger_row(
    d: &mut Draft<'_, Books, DeleteLedgerRow>,
    row: EntityRef<LedgerRow>,
) -> Result<(), Error> {
    d.delete(row)
}

#[derive(Debug)]
pub enum SealRefusal {
    IntentionalAbort,
    Host(Error),
}

impl From<Error> for SealRefusal {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

#[worth_query_host::action(
    name = "authority.seal_ledger_row",
    subject = row,
    requires = Ability::Approve,
    writes(LedgerRow::SEALED, Note)
)]
pub fn seal_ledger_row(
    d: &mut Draft<'_, Books, SealLedgerRow>,
    row: EntityRef<LedgerRow>,
    new_sealed: u64,
    abort_after_write: bool,
) -> Result<EntityRef<Note>, SealRefusal> {
    d.set(row, LedgerRow::SEALED, new_sealed)?;
    let note = d.insert(Note { value: new_sealed })?;
    if abort_after_write {
        return Err(SealRefusal::IntentionalAbort);
    }
    Ok(note)
}

#[worth_query_host::action(
    name = "authority.outer_compose",
    writes(Note),
    writes_from(SealLedgerRow)
)]
pub fn outer_compose(
    d: &mut Draft<'_, Books, OuterCompose>,
    row: EntityRef<LedgerRow>,
    new_sealed: u64,
    outer_scope: Option<ScopeKey>,
    catch_abort: bool,
) -> Result<Option<EntityRef<Note>>, SealRefusal> {
    if let Some(scope) = outer_scope {
        d.in_scope(scope);
    }
    match d.subaction(SealLedgerRow {
        row,
        new_sealed,
        abort_after_write: catch_abort,
    }) {
        Ok(note) => Ok(Some(note)),
        Err(SealRefusal::IntentionalAbort) if catch_abort => {
            // Outer catches subaction's domain Err and tries to commit Ok!
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

#[worth_query_host::action(name = "authority.seed_note", writes(Note))]
pub fn seed_note(d: &mut Draft<'_, Books, SeedNote>, value: u64) -> Result<EntityRef<Note>, Error> {
    d.insert(Note { value })
}

#[worth_query_host::action(name = "authority.ask_score", subject = note, writes(ScoreAnswer))]
pub fn ask_score(
    d: &mut Draft<'_, Books, AskScore>,
    note: EntityRef<Note>,
) -> Result<EntityRef<ScoreAnswer>, Error> {
    Ok(d.request_answer::<ScoreAnswer>(note)?.row())
}

worth_program! {
    pub struct Books;
    name: "authority.books",
    declare: [
        JobRun,
        Period,
        LedgerRow,
        Note,
        Score,
        ScoreAnswer,
        BeginPeriod,
        ClosePeriod,
        DeleteAndReinsertPeriod,
        SeedLedgerRow,
        DeleteLedgerRow,
        SealLedgerRow,
        OuterCompose,
        SeedNote,
        AskScore,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open_books() -> worth_query_host::Home<Books> {
    worth_query_open::HomeBuilder::<Books>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_recipe::<Score>(|r, note| Ok(r.field(*note, Note::VALUE)?.present().unwrap_or(0)))
        .bind_answer_check::<ScoreAnswer>(|_, _, _, _| Ok(()))
        .open()
        .unwrap()
        .0
}

#[test]
fn begin_period_forging_closed_state_is_refused_at_runtime() {
    let home = open_books();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();

    // Legitimate insert with initial = PeriodState::Open succeeds.
    let (open_id, _) = editor
        .act(Run::fresh(BeginPeriod {
            code: 1,
            forge_closed: false,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        editor.pin().unwrap().row(open_id).unwrap().state,
        PeriodState::Open
    );

    // Post-.build() mutation forging state = PeriodState::Closed is refused by born/confine.
    let head = editor.pin().unwrap().commit();
    let forged = editor.act(Run::fresh(BeginPeriod {
        code: 2,
        forge_closed: true,
    }));
    assert!(
        forged.is_err(),
        "forged initial state must be refused at runtime, got {forged:?}"
    );
    assert_eq!(editor.pin().unwrap().commit(), head);
}

#[test]
fn delete_and_reinsert_of_moved_written_by_field_and_frozen_row_is_refused() {
    let home = open_books();
    let who = principal(&home, "owner", &[OWNER, &[Ability::Approve]].concat());
    let s = home.session(who).unwrap();

    // Positive control: deleting a row whose written_by field is still at initial succeeds.
    let (fresh_row, _) = s
        .act(Run::fresh(SeedLedgerRow { tag: 10 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(DeleteLedgerRow { row: fresh_row }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(!s.pin().unwrap().exists(fresh_row).unwrap());

    // Once SealLedgerRow moves `sealed` off initial (0 -> 7), an unlisted deleter is refused!
    let (moved_row, _) = s
        .act(Run::fresh(SeedLedgerRow { tag: 20 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(SealLedgerRow {
        row: moved_row,
        new_sealed: 7,
        abort_after_write: false,
    }))
    .unwrap()
    .executed()
    .unwrap();
    let head = s.pin().unwrap().commit();
    let refused = s.act(Run::fresh(DeleteLedgerRow { row: moved_row }));
    assert!(
        refused.is_err(),
        "unlisted delete of moved written_by field must be refused, got {refused:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    assert_eq!(s.pin().unwrap().row(moved_row).unwrap().sealed, 7);

    // Same for a frozen terminal Period row (delete + reinsert cannot unfreeze it).
    let (period, _) = s
        .act(Run::fresh(BeginPeriod {
            code: 2026,
            forge_closed: false,
        }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(ClosePeriod { period }))
        .and_then(Acted::executed)
        .unwrap();
    let closed_head = s.pin().unwrap().commit();
    let unfreeze = s.act(Run::fresh(DeleteAndReinsertPeriod {
        period,
        reinsert_code: 2026,
    }));
    assert!(
        unfreeze.is_err(),
        "delete+reinsert of frozen closed Period must be refused, got {unfreeze:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), closed_head);
    assert_eq!(
        s.pin().unwrap().row(period).unwrap().state,
        PeriodState::Closed
    );
}

#[test]
fn subaction_resets_scope_checks_requires_credits_written_by_and_poisons_caught_failure() {
    let home = open_books();
    let other_scope = EDITED_ELSEWHERE[0];

    // Editor holds Read+Write (NOT Approve) on both scopes; approver also holds Approve.
    let editor_id = principal(&home, "editor", EDITOR);
    let approver_id = principal(&home, "approver", &[OWNER, &[Ability::Approve]].concat());
    grant(
        &home,
        ("editor@other", editor_id),
        EDITOR,
        GrantTarget::Scope(other_scope),
    );
    grant(
        &home,
        ("approver@other", approver_id),
        &[OWNER, &[Ability::Approve]].concat(),
        GrantTarget::Scope(other_scope),
    );
    let editor = home.session(editor_id).unwrap();
    let approver = home.session(approver_id).unwrap();

    let (row, _) = approver
        .act(Run::fresh(SeedLedgerRow { tag: 1 }))
        .and_then(Acted::executed)
        .unwrap();

    // 1. Subaction `B`'s `requires = Ability::Approve` is checked against `B`'s subject:
    //    `editor` lacks `Approve`, so `OuterCompose` (which itself has no `requires`) is refused.
    let missing_right = editor.act(Run::fresh(OuterCompose {
        row,
        new_sealed: 42,
        outer_scope: None,
        catch_abort: false,
    }));
    assert!(
        missing_right.is_err(),
        "subaction must enforce B's requires on B's subject, got {missing_right:?}"
    );
    assert_eq!(approver.pin().unwrap().row(row).unwrap().sealed, 0);

    // 2. Caught failed subaction (`B` writes guarded field then returns Err; outer `A` catches
    //    and returns Ok): commit MUST be poisoned/refused and `row.sealed` MUST stay 0!
    let head = approver.pin().unwrap().commit();
    let caught = approver.act(Run::fresh(OuterCompose {
        row,
        new_sealed: 99,
        outer_scope: None,
        catch_abort: true,
    }));
    assert!(
        caught.is_err(),
        "caught failed subaction writes must never commit, got {caught:?}"
    );
    assert_eq!(approver.pin().unwrap().commit(), head);
    assert_eq!(approver.pin().unwrap().row(row).unwrap().sealed, 0);

    // 3. Authorized subaction `B` inside outer `A` (unlisted in `written_by`) succeeds because
    //    `WriteLog` credits `B`, AND `in_scope` is reset to `ScopeKey::DEFAULT` on subaction entry
    //    (so `note` inserted by `B` lands in DEFAULT, visible to a DEFAULT-only viewer, NOT `other_scope`).
    let default_viewer_id = principal(&home, "default_viewer", &[Ability::Read]);
    let default_viewer = home.session(default_viewer_id).unwrap();

    let (note, _) = approver
        .act(Run::fresh(OuterCompose {
            row,
            new_sealed: 55,
            outer_scope: Some(other_scope),
            catch_abort: false,
        }))
        .unwrap()
        .executed()
        .unwrap();
    let note = note.expect("subaction inserted note");
    assert_eq!(approver.pin().unwrap().row(row).unwrap().sealed, 55);
    assert!(
        default_viewer.pin().unwrap().exists(note).unwrap(),
        "subaction must reset in_scope to DEFAULT instead of inheriting outer_scope"
    );
}

#[test]
fn assembly_refuses_quorum_or_fresh_auth_subaction_and_invalid_written_by_writers() {
    // 1. Composing a quorum subaction is refused at ProgramDecl::assemble.
    mod bad_quorum_sub {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "bq.item")]
        pub struct Item {
            pub v: u64,
        }
        #[derive(worth_query_decl::WorthApprovalCase)]
        #[worth(name = "bq.case", subject = Item, reads(Item::V), output = Item)]
        pub struct ItemCase;
        const ONE: QuorumExpr = QuorumExpr::AtLeast {
            count: NonZeroU8::MIN,
            ability: Ability::Approve,
            distinct_from_authors: true,
        };
        #[derive(WorthAction)]
        #[worth(name = "bq.quorum", subject = item, writes(Item), quorum = ONE, approves = ItemCase)]
        pub struct QuorumSub {
            pub item: EntityRef<Item>,
        }
        #[derive(WorthAction)]
        #[worth(name = "bq.outer", writes_from(QuorumSub))]
        pub struct Outer {}
        worth_program! {
            pub struct Prog;
            name: "bq.prog",
            declare: [Item, QuorumSub, Outer],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let quorum_err = ProgramDecl::of::<bad_quorum_sub::Prog>().unwrap_err();
    assert!(
        quorum_err.to_string().contains("quorum"),
        "expected quorum subaction refusal, got {quorum_err}"
    );

    // 2. Composing a fresh_auth subaction is refused at ProgramDecl::assemble.
    mod bad_fresh_sub {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "bf.item")]
        pub struct Item {
            pub v: u64,
        }
        #[derive(WorthAction)]
        #[worth(name = "bf.fresh", subject = item, writes(Item), fresh_auth(max_age_secs = 60))]
        pub struct FreshSub {
            pub item: EntityRef<Item>,
        }
        #[derive(WorthAction)]
        #[worth(name = "bf.outer", writes_from(FreshSub))]
        pub struct Outer {}
        worth_program! {
            pub struct Prog;
            name: "bf.prog",
            declare: [Item, FreshSub, Outer],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let fresh_err = ProgramDecl::of::<bad_fresh_sub::Prog>().unwrap_err();
    assert!(
        fresh_err.to_string().contains("fresh_auth"),
        "expected fresh_auth subaction refusal, got {fresh_err}"
    );

    // 3. `written_by(NonWriter)` where `NonWriter` does not declare a write to the entity/field.
    mod bad_nonwriter {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "bn.item")]
        pub struct Item {
            #[worth(written_by(NonWriter), initial = 0)]
            pub state: u64,
        }
        #[derive(WorthEntity)]
        #[worth(name = "bn.other")]
        pub struct Other {
            pub v: u64,
        }
        #[derive(WorthAction)]
        #[worth(name = "bn.nonwriter", writes(Other))]
        pub struct NonWriter {}
        worth_program! {
            pub struct Prog;
            name: "bn.prog",
            declare: [Item, Other, NonWriter],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let nonwriter_err = ProgramDecl::of::<bad_nonwriter::Prog>().unwrap_err();
    assert!(
        nonwriter_err.to_string().contains("written_by"),
        "expected non-writer written_by refusal, got {nonwriter_err}"
    );

    // 4. `written_by(MissingAction)` where `MissingAction` is unregistered.
    mod bad_missing_writer {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "bm.item")]
        pub struct Item {
            #[worth(written_by(MissingAction), initial = 0)]
            pub state: u64,
        }
        #[derive(WorthAction)]
        #[worth(name = "bm.missing", writes(Item))]
        pub struct MissingAction {}
        worth_program! {
            pub struct Prog;
            name: "bm.prog",
            declare: [Item],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let missing_err = ProgramDecl::of::<bad_missing_writer::Prog>().unwrap_err();
    assert!(
        missing_err.to_string().contains("bm.missing")
            && missing_err.to_string().contains("does not declare"),
        "expected missing written_by refusal, got {missing_err}"
    );
}

#[test]
fn open_refuses_missing_with_resource_before_touching_media() {
    mod needs_res {
        use super::*;
        #[derive(Clone)]
        pub struct Signer;
        #[derive(WorthEntity)]
        #[worth(name = "nr.item")]
        pub struct Item {
            pub v: u64,
        }
        #[worth_query_host::action(name = "nr.write", writes(Item), with = Signer)]
        pub fn write(
            d: &mut Draft<'_, Prog, Write>,
            _signer: &Signer,
        ) -> Result<EntityRef<Item>, Error> {
            d.insert(Item { v: 1 })
        }
        worth_program! {
            pub struct Prog;
            name: "nr.prog",
            resources: [Signer],
            declare: [Item, Write],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let disk = RamDisk::new();
    let res = worth_query_open::HomeBuilder::<needs_res::Prog>::new(RamMedia::new(&disk), config())
        .open();
    assert!(
        res.is_err(),
        "open() must refuse when a required `with` resource was not provided"
    );
    // Reopening the same fresh RamDisk WITH the resource proves media was untouched!
    let (_home, report) =
        worth_query_open::HomeBuilder::<needs_res::Prog>::new(RamMedia::new(&disk), config())
            .provide(needs_res::Signer)
            .open()
            .unwrap();
    assert!(!report.from_checkpoint);
}

#[test]
fn principal_new_refuses_non_principal_table() {
    let home = open_books();
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who).unwrap();
    let (note, _) = session
        .act(Run::fresh(SeedNote { value: 7 }))
        .and_then(Acted::executed)
        .unwrap();

    // Real host principal succeeds.
    assert!(Principal::new(who).is_ok());

    // EntityId from a non-principal table (`Note`) is refused with WrongTable!
    let bad = Principal::new(note.id());
    assert!(
        matches!(bad, Err(worth_query_decl::Error::WrongTable { .. })),
        "Principal::new must refuse non-principal table, got {bad:?}"
    );
}

#[test]
fn try_supply_refuses_forged_action_decl_shadowing_declared_action_or_writing_non_answer() {
    let home = open_books();
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let (note, _) = s
        .act(Run::fresh(SeedNote { value: 5 }))
        .and_then(Acted::executed)
        .unwrap();
    let (answer, _) = s
        .act(Run::fresh(AskScore { note }))
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();

    let grant = OpsHome::new(&home)
        .platform_record_grant::<JobRun>()
        .unwrap();

    // Forged PlatformSupply #1: shadows declared action name `authority.close_period`!
    struct ShadowSupply {
        row: EntityRef<ScoreAnswer>,
    }
    #[derive(Clone, WorthAction)]
    #[worth(name = "authority.close_period", writes(ScoreAnswer))]
    struct ShadowAction;
    impl PlatformSupply<Books> for ShadowSupply {
        type Action = ShadowAction;
        type Answer = ScoreAnswer;
        type Output = ();
        type Refusal = Error;
        fn row(&self) -> EntityRef<ScoreAnswer> {
            self.row
        }
        fn apply(
            &mut self,
            _d: &mut Draft<'_, Books, ShadowAction>,
            _grant: &worth_query_ops::PlatformRecordGrant<Books>,
        ) -> Result<(), Error> {
            Ok(())
        }
    }
    let shadowed = s.try_supply(&grant, ShadowSupply { row: answer });
    assert!(
        shadowed.is_err(),
        "try_supply must refuse ActionDecl shadowing a declared action, got {shadowed:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);

    // Forged PlatformSupply #2: declares a write to a non-answer entity (`Period`)!
    struct BroadSupply {
        row: EntityRef<ScoreAnswer>,
    }
    #[derive(Clone, WorthAction)]
    #[worth(name = "authority.forged_supply_broad", writes(ScoreAnswer, Period))]
    struct BroadAction;
    impl PlatformSupply<Books> for BroadSupply {
        type Action = BroadAction;
        type Answer = ScoreAnswer;
        type Output = ();
        type Refusal = Error;
        fn row(&self) -> EntityRef<ScoreAnswer> {
            self.row
        }
        fn apply(
            &mut self,
            _d: &mut Draft<'_, Books, BroadAction>,
            _grant: &worth_query_ops::PlatformRecordGrant<Books>,
        ) -> Result<(), Error> {
            Ok(())
        }
    }
    let broad = s.try_supply(&grant, BroadSupply { row: answer });
    assert!(
        broad.is_err(),
        "try_supply must refuse ActionDecl writing a non-answer entity, got {broad:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn field_scoped_home_entity_write_updates_declared_field_and_confines_siblings() {
    use worth_query_decl::lowering::WritesField;
    use worth_query_host::InstalledAction;

    #[derive(WorthEntity)]
    #[worth(name = "fwa.supplier", scope = home)]
    pub struct Supplier {
        pub code: u64,
        pub tier: u64,
    }

    #[worth_query_host::action(name = "fwa.seed_supplier", writes(Supplier))]
    pub fn seed_supplier(
        d: &mut Draft<'_, HomeProg, SeedSupplier>,
        code: u64,
        tier: u64,
    ) -> Result<EntityRef<Supplier>, Error> {
        d.insert(Supplier { code, tier })
    }

    #[worth_query_host::action(
        name = "fwa.retag_supplier",
        subject = supplier,
        writes(Supplier::CODE)
    )]
    pub fn retag_supplier(
        d: &mut Draft<'_, HomeProg, RetagSupplier>,
        supplier: EntityRef<Supplier>,
        code: u64,
    ) -> Result<(), Error> {
        d.set(supplier, Supplier::CODE, code)
    }

    // Action whose `ActionDecl` declares only `Supplier::CODE`, with a forged
    // `WritesField<Supplier, <Supplier as worth_query_decl::lowering::GroupField<1>>::Marker>` (`TIER`) impl to verify runtime confinement in `confine`.
    #[derive(Clone, WorthAction)]
    #[worth(name = "fwa.forged_sibling_write", subject = supplier, writes(Supplier::CODE))]
    pub struct ForgedSiblingWrite {
        pub supplier: EntityRef<Supplier>,
        pub tier: u64,
    }
    impl WritesField<Supplier, <Supplier as worth_query_decl::lowering::GroupField<1>>::Marker>
        for ForgedSiblingWrite
    {
    }
    impl InstalledAction<HomeProg> for ForgedSiblingWrite {
        type Output = ();
        type Refusal = Error;
        fn apply(
            draft: &mut Draft<'_, HomeProg, Self>,
            input: Self,
            _resources: &<HomeProg as worth_query_decl::lowering::ProgramScope>::Resources,
        ) -> Result<(), Error> {
            draft.set(input.supplier, Supplier::TIER, input.tier)
        }
    }

    worth_program! {
        pub struct HomeProg;
        name: "fwa.home_prog",
        declare: [Supplier, SeedSupplier, RetagSupplier, ForgedSiblingWrite],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) =
        worth_query_open::HomeBuilder::<HomeProg>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let (supplier, _) = s
        .act(Run::fresh(SeedSupplier { code: 10, tier: 1 }))
        .and_then(Acted::executed)
        .unwrap();

    // Legitimate field-scoped write `writes(Supplier::CODE)` succeeds on `scope = home`.
    s.act(Run::fresh(RetagSupplier { supplier, code: 20 }))
        .and_then(Acted::executed)
        .unwrap();
    let row = s.home_row(supplier).unwrap().decode().unwrap();
    assert_eq!((row.code, row.tier), (20, 1));

    // Undeclared sibling field `Supplier::TIER` is refused by `confine` at runtime.
    let refused = s.act(Run::fresh(ForgedSiblingWrite { supplier, tier: 99 }));
    assert!(
        refused.is_err(),
        "forged sibling field write on home entity must be refused, got {refused:?}"
    );
    let after = s.home_row(supplier).unwrap().decode().unwrap();
    assert_eq!((after.code, after.tier), (20, 1));
}

#[test]
fn unrelate_identified_refuses_resetting_moved_written_by_relation_payload_field() {
    use worth_query_decl::{EntityId, WorthRelation};
    use worth_query_ops::{OpsDraftAdvancedExt, RelationId};

    #[derive(WorthEntity)]
    #[worth(name = "fwa.rel_node")]
    pub struct RelNode {
        pub tag: u64,
    }

    #[derive(WorthRelation)]
    #[worth(name = "fwa.endorsement", from = RelNode, to = RelNode, identifiable)]
    pub struct Endorsement {
        pub weight: u64,
        #[worth(written_by(LockEndorsement), initial = 0)]
        pub locked: u64,
    }

    #[derive(Clone, Copy, Debug, WorthBinaryValue)]
    #[worth(name = "fwa.endorsement_handle")]
    pub struct EndorsementHandle(pub EntityId);

    #[worth_query_host::action(name = "fwa.seed_nodes", writes(RelNode, Endorsement))]
    pub fn seed_nodes(
        d: &mut Draft<'_, RelProg, SeedNodes>,
    ) -> Result<
        (
            EntityRef<RelNode>,
            EntityRef<RelNode>,
            RelationId<Endorsement>,
        ),
        Error,
    > {
        let a = d.insert(RelNode { tag: 1 })?;
        let b = d.insert(RelNode { tag: 2 })?;
        let edge = d.relate_identified(
            a,
            b,
            Endorsement {
                weight: 5,
                locked: 0,
            },
        )?;
        Ok((a, b, edge))
    }

    #[worth_query_host::action(name = "fwa.lock_endorsement", writes(Endorsement::LOCKED))]
    pub fn lock_endorsement(
        d: &mut Draft<'_, RelProg, LockEndorsement>,
        edge: EndorsementHandle,
        locked: u64,
    ) -> Result<(), Error> {
        let id = RelationId::<Endorsement>::new(edge.0)?;
        d.set_payload(id, Endorsement::LOCKED, locked)
    }

    #[worth_query_host::action(name = "fwa.replace_endorsement", writes(Endorsement))]
    pub fn replace_endorsement(
        d: &mut Draft<'_, RelProg, ReplaceEndorsement>,
        edge: EndorsementHandle,
        from: EntityRef<RelNode>,
        to: EntityRef<RelNode>,
        weight: u64,
    ) -> Result<RelationId<Endorsement>, Error> {
        let id = RelationId::<Endorsement>::new(edge.0)?;
        d.unrelate_identified(id)?;
        d.relate_identified(from, to, Endorsement { weight, locked: 0 })
    }

    worth_program! {
        pub struct RelProg;
        name: "fwa.rel_prog",
        declare: [RelNode, Endorsement, SeedNodes, LockEndorsement, ReplaceEndorsement],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) =
        worth_query_open::HomeBuilder::<RelProg>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let ((a, b, edge), _) = s
        .act(Run::fresh(SeedNodes {}))
        .and_then(Acted::executed)
        .unwrap();

    // Positive control: replacing an identified edge whose guarded payload field is still
    // at `initial = 0` succeeds.
    let (replaced, _) = s
        .act(Run::fresh(ReplaceEndorsement {
            edge: EndorsementHandle(edge.id()),
            from: a,
            to: b,
            weight: 10,
        }))
        .and_then(Acted::executed)
        .unwrap();

    // Once `LockEndorsement` moves `locked` off `initial` (0 -> 1), an unlisted action
    // with `writes(Endorsement)` cannot reset it via `unrelate_identified` + `relate_identified`.
    s.act(Run::fresh(LockEndorsement {
        edge: EndorsementHandle(replaced.id()),
        locked: 1,
    }))
    .and_then(Acted::executed)
    .unwrap();
    let head = s.pin().unwrap().commit();
    let reset_attempt = s.act(Run::fresh(ReplaceEndorsement {
        edge: EndorsementHandle(replaced.id()),
        from: a,
        to: b,
        weight: 20,
    }));
    assert!(
        reset_attempt.is_err(),
        "unrelate_identified on moved written_by relation payload field must be refused, got {reset_attempt:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn assembly_refuses_reviewed_subaction_from_latest_action_and_allows_reviewed_outer() {
    mod bad_reviewed_sub {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "br.item")]
        pub struct Item {
            pub v: u64,
        }
        #[derive(WorthAction)]
        #[worth(name = "br.rev_sub", basis = reviewed, writes(Item))]
        pub struct RevSub {}
        #[derive(WorthAction)]
        #[worth(name = "br.latest_outer", writes_from(RevSub))]
        pub struct LatestOuter {}
        worth_program! {
            pub struct Prog;
            name: "br.prog",
            declare: [Item, RevSub, LatestOuter],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    let err = ProgramDecl::of::<bad_reviewed_sub::Prog>().unwrap_err();
    assert!(
        err.to_string().contains("reviewed"),
        "expected reviewed-basis subaction refusal, got {err}"
    );

    mod ok_reviewed_sub {
        use super::*;
        #[derive(WorthEntity)]
        #[worth(name = "or.item")]
        pub struct Item {
            pub v: u64,
        }
        #[derive(WorthAction)]
        #[worth(name = "or.rev_sub", basis = reviewed, writes(Item))]
        pub struct RevSub {}
        #[derive(WorthAction)]
        #[worth(name = "or.rev_outer", basis = reviewed, writes_from(RevSub))]
        pub struct RevOuter {}
        worth_program! {
            pub struct Prog;
            name: "or.prog",
            declare: [Item, RevSub, RevOuter],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    }
    assert!(ProgramDecl::of::<ok_reviewed_sub::Prog>().is_ok());
}

#[test]
fn cascade_delete_refuses_wiping_moved_written_by_field_on_owned_descendant() {
    #[derive(WorthEntity)]
    #[worth(name = "fwa.folder")]
    pub struct Folder {
        pub label: u64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "fwa.clause", owned_by = Folder)]
    pub struct Clause {
        pub tag: u64,
        #[worth(written_by(ApproveClause, PurgeFolder), initial = 0)]
        pub approved: u64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "fwa.sub_clause", owned_by = Clause)]
    pub struct SubClause {
        pub rank: u64,
        #[worth(written_by(SealSubClause, PurgeFolder), initial = 0)]
        pub sealed: u64,
    }

    #[worth_query_host::action(name = "fwa.seed_tree", writes(Folder, Clause, SubClause))]
    pub fn seed_tree(
        d: &mut Draft<'_, TreeProg, SeedTree>,
        label: u64,
    ) -> Result<(EntityRef<Folder>, EntityRef<Clause>, EntityRef<SubClause>), Error> {
        let folder = d.insert(Folder { label })?;
        let clause = d.insert_owned(folder, NewClause { tag: label }.build()?)?;
        let sub = d.insert_owned(clause, NewSubClause { rank: label }.build()?)?;
        Ok((folder, clause, sub))
    }

    #[worth_query_host::action(name = "fwa.approve_clause", writes(Clause::APPROVED))]
    pub fn approve_clause(
        d: &mut Draft<'_, TreeProg, ApproveClause>,
        clause: EntityRef<Clause>,
    ) -> Result<(), Error> {
        d.set(clause, Clause::APPROVED, 1)
    }

    #[worth_query_host::action(name = "fwa.seal_sub_clause", writes(SubClause::SEALED))]
    pub fn seal_sub_clause(
        d: &mut Draft<'_, TreeProg, SealSubClause>,
        sub: EntityRef<SubClause>,
    ) -> Result<(), Error> {
        d.set(sub, SubClause::SEALED, 1)
    }

    #[worth_query_host::action(name = "fwa.delete_folder", writes(Folder))]
    pub fn delete_folder(
        d: &mut Draft<'_, TreeProg, DeleteFolder>,
        folder: EntityRef<Folder>,
    ) -> Result<(), Error> {
        d.delete(folder)
    }

    #[worth_query_host::action(name = "fwa.purge_folder", writes(Folder, Clause, SubClause))]
    pub fn purge_folder(
        d: &mut Draft<'_, TreeProg, PurgeFolder>,
        folder: EntityRef<Folder>,
    ) -> Result<(), Error> {
        d.delete(folder)
    }

    worth_program! {
        pub struct TreeProg;
        name: "fwa.tree_prog",
        declare: [
            Folder,
            Clause,
            SubClause,
            SeedTree,
            ApproveClause,
            SealSubClause,
            DeleteFolder,
            PurgeFolder,
        ],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) =
        worth_query_open::HomeBuilder::<TreeProg>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();

    // Positive control 1: deleting a parent whose owned descendants are all still at `initial` succeeds.
    let ((f0, c0, sc0), _) = s
        .act(Run::fresh(SeedTree { label: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(DeleteFolder { folder: f0 }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert!(!pin.exists(f0).unwrap() && !pin.exists(c0).unwrap() && !pin.exists(sc0).unwrap());

    // Adversarial 1: moving direct owned child's guarded field off `initial` blocks unlisted parent delete.
    let ((f1, c1, _sc1), _) = s
        .act(Run::fresh(SeedTree { label: 2 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(ApproveClause { clause: c1 }))
        .and_then(Acted::executed)
        .unwrap();
    let head1 = s.pin().unwrap().commit();
    let refused1 = s.act(Run::fresh(DeleteFolder { folder: f1 }));
    assert!(
        refused1.is_err(),
        "cascade delete must refuse wiping moved written_by field on owned child, got {refused1:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head1);
    assert_eq!(s.pin().unwrap().row(c1).unwrap().approved, 1);

    // Adversarial 2: moving recursive grandchild's guarded field off `initial` also blocks unlisted parent delete.
    let ((f2, c2, sc2), _) = s
        .act(Run::fresh(SeedTree { label: 3 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(SealSubClause { sub: sc2 }))
        .and_then(Acted::executed)
        .unwrap();
    let head2 = s.pin().unwrap().commit();
    let refused2 = s.act(Run::fresh(DeleteFolder { folder: f2 }));
    assert!(
        refused2.is_err(),
        "cascade delete must refuse wiping moved written_by field on owned grandchild, got {refused2:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head2);
    assert_eq!(s.pin().unwrap().row(sc2).unwrap().sealed, 1);

    // Positive control 2: a listed writer (`PurgeFolder`) may cascade-delete even after fields moved.
    s.act(Run::fresh(PurgeFolder { folder: f2 }))
        .and_then(Acted::executed)
        .unwrap();
    let pin2 = s.pin().unwrap();
    assert!(!pin2.exists(f2).unwrap() && !pin2.exists(c2).unwrap() && !pin2.exists(sc2).unwrap());
}

#[test]
fn cascade_delete_refusal_on_hidden_owned_child_is_value_independent_across_twins() {
    use worth_query_decl::Rights;
    use worth_query_host::{grant_named, Grant};

    #[derive(WorthEntity)]
    #[worth(name = "authority.dossier")]
    pub struct Dossier {
        pub code: u64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "authority.attachment", owned_by = Dossier)]
    pub struct Attachment {
        pub label: u64,
        #[worth(written_by(ApproveAttachment), initial = 0)]
        pub approved: u64,
    }

    #[worth_query_host::action(name = "authority.seed_dossier", writes(Dossier, Attachment))]
    pub fn seed_dossier(
        d: &mut Draft<'_, TwinProg, SeedDossier>,
    ) -> Result<(EntityRef<Dossier>, EntityRef<Attachment>), Error> {
        let dossier = d.insert(Dossier { code: 1 })?;
        let attachment = d.insert_owned(dossier, NewAttachment { label: 7 }.build()?)?;
        Ok((dossier, attachment))
    }

    #[worth_query_host::action(name = "authority.approve_attachment", writes(Attachment::APPROVED))]
    pub fn approve_attachment(
        d: &mut Draft<'_, TwinProg, ApproveAttachment>,
        attachment: EntityRef<Attachment>,
    ) -> Result<(), Error> {
        d.set(attachment, Attachment::APPROVED, 1)
    }

    #[worth_query_host::action(name = "authority.delete_dossier", writes(Dossier))]
    pub fn delete_dossier(
        d: &mut Draft<'_, TwinProg, DeleteDossier>,
        dossier: EntityRef<Dossier>,
    ) -> Result<(), Error> {
        d.delete(dossier)
    }

    worth_program! {
        pub struct TwinProg;
        name: "authority.twin_prog",
        declare: [Dossier, Attachment, SeedDossier, ApproveAttachment, DeleteDossier],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let run_world = |move_hidden_field: bool| {
        let (home, _) = worth_query_open::HomeBuilder::<TwinProg>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .open()
        .unwrap();
        let owner_id = principal(&home, "owner", OWNER);
        // `caller` sees and writes `DEFAULT` (where `Dossier` lives), and is explicitly
        // denied `Read` on the owned child row `attachment`.
        let caller_id = principal(&home, "caller", EDITOR);
        let owner = home.session(owner_id).unwrap();
        let caller = home.session(caller_id).unwrap();

        let ((dossier, attachment), _) = owner
            .act(Run::fresh(SeedDossier {}))
            .and_then(Acted::executed)
            .unwrap();
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                grant_named(b"hide-attachment"),
                caller_id,
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(attachment.id()),
            ))
        })
        .unwrap();
        if move_hidden_field {
            owner
                .act(Run::fresh(ApproveAttachment { attachment }))
                .and_then(Acted::executed)
                .unwrap();
        }
        assert!(caller.pin().unwrap().exists(dossier).unwrap());
        assert!(!caller.pin().unwrap().exists(attachment).unwrap());

        let head = caller.pin().unwrap().commit();
        let err = caller
            .act(Run::fresh(DeleteDossier { dossier }))
            .expect_err("deleting parent with hidden guarded child must refuse");
        assert_eq!(caller.pin().unwrap().commit(), head);
        assert!(owner.pin().unwrap().exists(attachment).unwrap());
        (err.code(), err.category(), err.to_string())
    };

    let at_initial = run_world(false);
    let moved = run_world(true);
    assert_eq!(
        at_initial, moved,
        "hidden owned child deletion refusal must be identical whether written_by field is at initial or moved"
    );
    assert!(
        !at_initial.2.contains("approved"),
        "refusal on undisclosed child must not leak field name `approved`: {}",
        at_initial.2
    );
}

#[test]
fn on_delete_cascade_source_enforces_written_by_guarded_fields() {
    use worth_query_decl::WorthRelation;

    #[derive(WorthEntity)]
    #[worth(name = "authority.parent_target")]
    pub struct ParentTarget {
        pub code: u64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "authority.cascaded_source")]
    pub struct CascadedSource {
        pub tag: u64,
        #[worth(written_by(LockCascadedSource, PurgeParentTarget), initial = 0)]
        pub locked: u64,
    }

    #[derive(WorthRelation)]
    #[worth(
        name = "authority.cascades_from",
        from = CascadedSource,
        to = ParentTarget,
        on_delete = cascade
    )]
    pub struct CascadesFrom;

    #[worth_query_host::action(
        name = "authority.seed_cascade_pair",
        writes(ParentTarget, CascadedSource, CascadesFrom)
    )]
    pub fn seed_cascade_pair(
        d: &mut Draft<'_, CascadeProg, SeedCascadePair>,
        code: u64,
    ) -> Result<(EntityRef<ParentTarget>, EntityRef<CascadedSource>), Error> {
        let target = d.insert(ParentTarget { code })?;
        let source = d.insert(NewCascadedSource { tag: code }.build()?)?;
        d.relate::<CascadesFrom>(source, target)?;
        Ok((target, source))
    }

    #[worth_query_host::action(
        name = "authority.lock_cascaded_source",
        writes(CascadedSource::LOCKED)
    )]
    pub fn lock_cascaded_source(
        d: &mut Draft<'_, CascadeProg, LockCascadedSource>,
        source: EntityRef<CascadedSource>,
    ) -> Result<(), Error> {
        d.set(source, CascadedSource::LOCKED, 1)
    }

    #[worth_query_host::action(name = "authority.delete_parent_target", writes(ParentTarget))]
    pub fn delete_parent_target(
        d: &mut Draft<'_, CascadeProg, DeleteParentTarget>,
        target: EntityRef<ParentTarget>,
    ) -> Result<(), Error> {
        d.delete(target)
    }

    #[worth_query_host::action(
        name = "authority.purge_parent_target",
        writes(ParentTarget, CascadedSource)
    )]
    pub fn purge_parent_target(
        d: &mut Draft<'_, CascadeProg, PurgeParentTarget>,
        target: EntityRef<ParentTarget>,
    ) -> Result<(), Error> {
        d.delete(target)
    }

    worth_program! {
        pub struct CascadeProg;
        name: "authority.cascade_prog",
        declare: [
            ParentTarget,
            CascadedSource,
            CascadesFrom,
            SeedCascadePair,
            LockCascadedSource,
            DeleteParentTarget,
            PurgeParentTarget,
        ],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) =
        worth_query_open::HomeBuilder::<CascadeProg>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();

    // Positive control: deleting target when cascaded source's guarded field is at `initial` succeeds.
    let ((t0, src0), _) = s
        .act(Run::fresh(SeedCascadePair { code: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(DeleteParentTarget { target: t0 }))
        .and_then(Acted::executed)
        .unwrap();
    let pin0 = s.pin().unwrap();
    assert!(!pin0.exists(t0).unwrap() && !pin0.exists(src0).unwrap());

    // Adversarial: moving cascaded source's guarded field off `initial` blocks unlisted target delete.
    let ((t1, src1), _) = s
        .act(Run::fresh(SeedCascadePair { code: 2 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(LockCascadedSource { source: src1 }))
        .and_then(Acted::executed)
        .unwrap();
    let head = s.pin().unwrap().commit();
    let refused = s.act(Run::fresh(DeleteParentTarget { target: t1 }));
    assert!(
        refused.is_err(),
        "deleting target must refuse cascading a moved written_by field on source, got {refused:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    assert_eq!(s.pin().unwrap().row(src1).unwrap().locked, 1);

    // Positive control 2: listed writer (`PurgeParentTarget`) succeeds even after field moved.
    s.act(Run::fresh(PurgeParentTarget { target: t1 }))
        .and_then(Acted::executed)
        .unwrap();
    let pin1 = s.pin().unwrap();
    assert!(!pin1.exists(t1).unwrap() && !pin1.exists(src1).unwrap());
}

#[test]
fn endpoint_delete_enforces_written_by_guarded_fields_on_incident_identified_edges() {
    use worth_query_decl::{EntityId, WorthRelation};
    use worth_query_ops::{OpsDraftAdvancedExt, RelationId};

    #[derive(WorthEntity)]
    #[worth(name = "authority.endpoint_node")]
    pub struct EndpointNode {
        pub label: u64,
    }

    #[derive(WorthRelation)]
    #[worth(
        name = "authority.endpoint_edge",
        from = EndpointNode,
        to = EndpointNode,
        identifiable
    )]
    pub struct EndpointEdge {
        pub weight: u64,
        #[worth(written_by(SealEndpointEdge, PurgeEndpointNode), initial = 0)]
        pub sealed: u64,
    }

    #[derive(Clone, Copy, Debug, WorthBinaryValue)]
    #[worth(name = "authority.endpoint_edge_handle")]
    pub struct EdgeHandle(pub EntityId);

    #[worth_query_host::action(
        name = "authority.seed_endpoint_edge",
        writes(EndpointNode, EndpointEdge)
    )]
    pub fn seed_endpoint_edge(
        d: &mut Draft<'_, EdgeDeleteProg, SeedEndpointEdge>,
        label: u64,
    ) -> Result<
        (
            EntityRef<EndpointNode>,
            EntityRef<EndpointNode>,
            RelationId<EndpointEdge>,
        ),
        Error,
    > {
        let a = d.insert(EndpointNode { label })?;
        let b = d.insert(EndpointNode { label: label + 1 })?;
        let edge = d.relate_identified(
            a,
            b,
            EndpointEdge {
                weight: 1,
                sealed: 0,
            },
        )?;
        Ok((a, b, edge))
    }

    #[worth_query_host::action(name = "authority.seal_endpoint_edge", writes(EndpointEdge::SEALED))]
    pub fn seal_endpoint_edge(
        d: &mut Draft<'_, EdgeDeleteProg, SealEndpointEdge>,
        edge: EdgeHandle,
    ) -> Result<(), Error> {
        let id = RelationId::<EndpointEdge>::new(edge.0)?;
        d.set_payload(id, EndpointEdge::SEALED, 1)
    }

    #[worth_query_host::action(name = "authority.delete_endpoint_node", writes(EndpointNode))]
    pub fn delete_endpoint_node(
        d: &mut Draft<'_, EdgeDeleteProg, DeleteEndpointNode>,
        node: EntityRef<EndpointNode>,
    ) -> Result<(), Error> {
        d.delete(node)
    }

    #[worth_query_host::action(
        name = "authority.purge_endpoint_node",
        writes(EndpointNode, EndpointEdge)
    )]
    pub fn purge_endpoint_node(
        d: &mut Draft<'_, EdgeDeleteProg, PurgeEndpointNode>,
        node: EntityRef<EndpointNode>,
    ) -> Result<(), Error> {
        d.delete(node)
    }

    worth_program! {
        pub struct EdgeDeleteProg;
        name: "authority.edge_delete_prog",
        declare: [
            EndpointNode,
            EndpointEdge,
            SeedEndpointEdge,
            SealEndpointEdge,
            DeleteEndpointNode,
            PurgeEndpointNode,
        ],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) = worth_query_open::HomeBuilder::<EdgeDeleteProg>::new(
        RamMedia::new(&RamDisk::new()),
        config(),
    )
    .open()
    .unwrap();
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();

    // Positive control: deleting an endpoint when its incident identified edge is at `initial` succeeds.
    let ((a0, _b0, _e0), _) = s
        .act(Run::fresh(SeedEndpointEdge { label: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(DeleteEndpointNode { node: a0 }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(!s.pin().unwrap().exists(a0).unwrap());

    // Adversarial: once `SealEndpointEdge` moves `sealed` off `initial`, deleting either endpoint
    // with an unlisted action is refused.
    let ((a1, b1, e1), _) = s
        .act(Run::fresh(SeedEndpointEdge { label: 10 }))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(SealEndpointEdge {
        edge: EdgeHandle(e1.id()),
    }))
    .and_then(Acted::executed)
    .unwrap();
    let head = s.pin().unwrap().commit();
    for endpoint in [a1, b1] {
        let refused = s.act(Run::fresh(DeleteEndpointNode { node: endpoint }));
        assert!(
            refused.is_err(),
            "deleting endpoint must refuse removing incident identified edge with moved written_by field, got {refused:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }

    // Positive control 2: listed writer (`PurgeEndpointNode`) succeeds even after field moved.
    s.act(Run::fresh(PurgeEndpointNode { node: a1 }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(!s.pin().unwrap().exists(a1).unwrap());
}
