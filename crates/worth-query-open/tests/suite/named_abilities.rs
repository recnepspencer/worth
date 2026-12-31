//! A domain ability is its namespace and name, never its place in an
//! enum: a release that reorders a namespace's abilities, adds one before
//! them or lists namespaces in another order holds every grant an earlier
//! release wrote as the same ability, across a cold reopen and a restore,
//! and the same name in two namespaces is two abilities.
mod ledger;
mod wide;

use ledger::{after, before, Payroll};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{Ability, EntityId, EntityRef, Rights, WorthProgram};
use worth_query_host::{Acted, Grant, GrantTarget, Home, HomeId, Run, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::{BackupArchive, BackupRequest};

use super::directory_open::in_directory;
use super::fixture::{clock, entrant, grant, principal, EDITOR, HOME, SCOPE};

fn config(home: HomeId) -> HomeConfig {
    HomeConfig::new(home, clock(), CursorKey::new([5; 32]))
}

fn open<P: WorthProgram>(disk: &RamDisk) -> Home<P>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    worth_query_open::HomeBuilder::<P>::new(RamMedia::new(disk), config(HOME))
        .open()
        .unwrap()
        .0
}

/// Registers `name` able to enter `MAIN`, holding `Read` and `abilities`
/// on the shared scope's rows under the grant id `name`.
fn holder<P: WorthProgram>(home: &Home<P>, name: &str, abilities: &[Ability]) -> EntityId {
    let who = entrant(home, name);
    let mut held = vec![Ability::Read];
    held.extend_from_slice(abilities);
    grant(home, (name, who), &held, GrantTarget::Scope(SCOPE));
    who
}

/// A slip's note and a payslip's salary as a snapshot's reader observes
/// them, for either release's program.
macro_rules! seen {
    ($release:ident, $pin:expr, $rows:expr) => {{
        let (pin, (slip, payslip)) = ($pin, $rows);
        let slip = EntityRef::<$release::Slip>::new(slip).unwrap();
        let payslip = EntityRef::<$release::Payslip>::new(payslip).unwrap();
        [
            pin.view(slip).unwrap().note,
            pin.view(payslip).unwrap().salary,
        ]
    }};
}

/// Under `before`, a keeper files a slip and a payslip, and an auditor,
/// a publisher and a payroll officer each hold one ability.
fn books(disk: &RamDisk) -> ([EntityId; 3], (EntityId, EntityId)) {
    let home = open::<before::Books>(disk);
    let keeper = principal(&home, "keeper", EDITOR);
    let holders = [
        holder(&home, "auditor", &[before::Ledger::Audit.ability()]),
        holder(&home, "publisher", &[before::Ledger::Publish.ability()]),
        holder(&home, "payroll", &[Payroll::Audit.ability()]),
    ];
    let (rows, _) = home
        .session(keeper)
        .unwrap()
        .act(Run::fresh(keeper, before::Keep {}), |w, _| {
            let slip = w.insert(before::Slip {
                amount: 40,
                note: 7,
            })?;
            let payslip = w.insert(before::Payslip { salary: 900 })?;
            Ok((slip.id(), payslip.id()))
        })
        .and_then(Acted::executed)
        .unwrap();
    (holders, rows)
}

const NOTE: Disclosed<i64> = Disclosed::Present(7);
const SALARY: Disclosed<i64> = Disclosed::Present(900);
const HIDDEN: Disclosed<i64> = Disclosed::Withheld;
/// What the auditor, the publisher and the payroll officer observe.
const SEEN: [[Disclosed<i64>; 2]; 3] = [[NOTE, HIDDEN], [HIDDEN, HIDDEN], [HIDDEN, SALARY]];

#[test]
fn a_grant_keeps_its_named_ability_across_a_reordered_release_reopen_and_restore() {
    in_directory("named-abilities", |path| {
        let disk = RamDisk::new();
        let (holders, rows) = books(&disk);
        disk.crash();
        let [auditor, publisher, payroll] = holders;
        let home = open::<after::Books>(&disk);
        for (who, expected) in holders.into_iter().zip(SEEN) {
            let pin = home.session(who).unwrap().pin().unwrap();
            assert_eq!(seen!(after, pin, rows), expected);
        }
        let scope = GrantTarget::Scope(SCOPE);
        let can = |who, ability: after::Ledger| {
            let session = home.session(who).unwrap();
            session.can(ability.ability(), scope).unwrap()
        };
        assert!(can(auditor, after::Ledger::Audit));
        assert!(!can(auditor, after::Ledger::Publish));
        assert!(can(publisher, after::Ledger::Publish));
        assert!(!can(publisher, after::Ledger::Audit));
        assert!(!can(payroll, after::Ledger::Audit));
        // The ability `after` adds first is held by nobody it was not granted to.
        for who in holders {
            assert!(!can(who, after::Ledger::Export));
        }
        let export = after::Ledger::Export.ability();
        grant(&home, ("exporter", publisher), &[export], scope);
        assert!(can(publisher, after::Ledger::Export));
        drop(home);
        disk.crash();

        // `before` never declared the export, so it is held by no one there,
        // and the publisher keeps it when `after` opens the home again.
        let home = open::<before::Books>(&disk);
        let session = home.session(publisher).unwrap();
        assert!(!session.can(export, scope).unwrap());
        assert!(session
            .can(before::Ledger::Publish.ability(), scope)
            .unwrap());
        drop(session);
        drop(home);
        disk.crash();
        let home = open::<after::Books>(&disk);
        assert!(home.session(publisher).unwrap().can(export, scope).unwrap());

        // A backup taken under `after` restores under `before`.
        let request = BackupRequest {
            attempt: [2; 32],
            deployment: [3; 32],
            limits: RecoveryLimits::default(),
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let child = config(HomeId::from_bytes([72; 16]));
        let (restored, _) = worth_query_open::HomeBuilder::<before::Books>::new(
            RamMedia::new(&RamDisk::new()),
            child,
        )
        .recovery_source(worth_query_open::RecoveryOptions::new(
            HOME,
            request.deployment,
        ))
        .restore_isolated(archive.verify(receipt.id, request.limits).unwrap())
        .unwrap();
        for (who, expected) in holders.into_iter().zip(SEEN) {
            assert_eq!(
                seen!(before, restored.inspect(who).unwrap(), rows),
                expected
            );
        }
        restored.close().unwrap();
    });
}

#[test]
fn the_same_name_in_two_namespaces_is_two_abilities_one_grant_composes() {
    let ledger = after::Ledger::Audit.ability();
    let payroll = Payroll::Audit.ability();
    assert_ne!(ledger, payroll);
    let disk = RamDisk::new();
    let (_, rows) = books(&disk);
    let home = open::<after::Books>(&disk);
    let both = holder(&home, "both", &[payroll, ledger]);
    let pin = || home.session(both).unwrap().pin().unwrap();
    assert_eq!(seen!(after, pin(), rows), [NOTE, SALARY]);
    // Denying one namespace's audit on its row leaves the other's.
    let id = worth_query_host::grant_named(b"both-not-payroll");
    let on_payslip = GrantTarget::Entity(rows.1);
    let deny = Grant::deny(id, both, Rights::NONE.with(payroll), on_payslip);
    home.govern(|tx| tx.grant(&deny)).unwrap();
    assert_eq!(seen!(after, pin(), rows), [NOTE, HIDDEN]);
    let session = home.session(both).unwrap();
    assert!(!session.can(payroll, on_payslip).unwrap());
    assert!(session.can(ledger, GrantTarget::Entity(rows.0)).unwrap());
}
