mod movements;
use super::{plan, A};
use crate::suite::fixture::{config, owner, text, TempDir};
use worth_devtools::{
    AuditVerifier, EvidenceCoverage, ExpectedInterval, GateEvidence, TrustedAuditPolicy, Value,
};
use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, InvariantScope, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, Landing, RebacPolicy,
    Rights, WorthAbilities, WorthBranch, WorthEntity,
};
use worth_query_host::{Acted, CommitId, Draft, Error, Grant, GrantTarget, Home, Run, MAIN};
use worth_query_open::{RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::{AuditInterval, BackupArchive, RecordedAccount, SignedAnchor};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "build.abilities")]
pub enum BuildAbility {
    Override,
}

#[derive(WorthEntity)]
#[worth(name = "build.result")]
pub struct Build {
    pub evidence: BoundedString<192>,
    pub status: i64,
}
#[worth_query_host::action(name = "build.record", writes(Build))]
pub fn record(
    d: &mut Draft<'_, Builds, Record>,
    evidence: BoundedString<192>,
    status: i64,
) -> Result<EntityRef<Build>, Error> {
    d.insert(Build { evidence, status })
}

#[worth_query_host::action(name = "build.replace_and_delete", writes(Build))]
pub fn replace_and_delete(
    d: &mut Draft<'_, Builds, ReplaceAndDelete>,
    changed: EntityRef<Build>,
    replacement: BoundedString<192>,
    deleted: EntityRef<Build>,
) -> Result<(), Error> {
    d.set(changed, Build::EVIDENCE, replacement)?;
    d.delete(deleted)
}
fn whole(_: &Landing) -> InvariantScope {
    InvariantScope::Table
}
const CHECK: BranchGateDecl =
    BranchGateDecl::expression::<Build>("build.check", whole, "status >= 0")
        .bypassable_by(BuildAbility::Override.id());
pub struct Policy;
impl ::worth_query_decl::__macro::WorthDeclaration for Policy {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Policy {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("build.policy", &[CHECK], &[]);
}
#[derive(WorthBranch)]
#[worth(name="main",policy=Policy)]
pub struct Main;
worth_program! {
 pub struct Builds; name:"build",

    declare: [Policy, Main, Build, BuildAbility, Record, ReplaceAndDelete],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn audit_preserves_real_gate_bypass_and_scoped_ci_write() {
    let dir = TempDir::new("claims");
    let home =
        worth_query_open::HomeBuilder::<Builds>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .expect("home")
            .0;
    let actor = owner(&home);
    grant_merge(&home, &actor);
    let mut dst = BackupArchive::create(&dir.0).expect("archive");
    let storage = &home;
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(&mut dst, plan())
        .expect("base");
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .expect("activation");
    let commit = || actor.pin().expect("pin").commit();
    let write = |note: &str, status| {
        actor
            .act(Run::fresh(Record {
                evidence: text(note),
                status,
            }))
            .and_then(Acted::executed)
            .expect("write")
    };
    let ancestor = commit();
    let branches = actor.branches();
    let source = branches.create("candidate").expect("create");
    branches.switch(source).expect("switch");
    write("work", 1);
    let head = commit();
    branches.switch(MAIN).expect("main");
    let hex = |id: CommitId| id.to_bytes().map(|n| format!("{n:02x}")).concat();
    let note = format!(
        "{}|{}|{}|tests|runner|42",
        MAIN.get(),
        hex(head),
        hex(ancestor)
    );
    write(&note, 1);
    let digest = branches
        .review(worth_query_host::ReviewTarget::Merge(source))
        .expect("preview")
        .digest()
        .expect("digest");
    branches
        .merge_branch(source, Some(digest), None)
        .expect("land");
    write("waived", -1);
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut dst, 8)
        .expect("archive")
        .acknowledged
        .expect("ack");
    let coverage = dst
        .coverage(tip, RecoveryLimits::default())
        .expect("complete");
    use super::vectors::{BUILD_ID0, BUILD_ID1, BUILD_KEY, BUILD_SIG0, BUILD_SIG1};
    let expected = ExpectedInterval {
        enrollment: BUILD_ID0,
        terminal: BUILD_ID1,
        base_lsn: 8,
        last_lsn: 13,
    };
    let history = verify(&coverage, expected, BUILD_KEY, [BUILD_SIG0, BUILD_SIG1]);
    let last = history.records().last().expect("waiver");
    assert!(
        matches!(&last.account,RecordedAccount::Recorded(m) if m.bypassed==[CHECK.id()] && m.actor==actor.principal())
    );
    let claim = || GateEvidence {
        target: MAIN,
        source_head: head,
        bases: vec![ancestor],
        scope: b"tests".to_vec(),
        producer: Some(b"runner".to_vec()),
        policy_version: Some(42),
    };
    let matches = |values: &[Value]| {
        values
            .iter()
            .any(|v| matches!(v,Value::Text(s) if **s==note))
    };
    let key = history
        .records()
        .iter()
        .flat_map(|r| &r.writes)
        .find(|row| row.after.as_deref().is_some_and(matches))
        .expect("CI row");
    let inclusion = |expected: &GateEvidence| {
        history.gate_evidence(12, &key.key, expected, |cell| matches(cell).then(claim))
    };
    assert_eq!(inclusion(&claim()), EvidenceCoverage::Included);
    for changed in [
        GateEvidence {
            source_head: ancestor,
            ..claim()
        },
        GateEvidence {
            target: source,
            ..claim()
        },
        GateEvidence {
            bases: vec![],
            ..claim()
        },
        GateEvidence {
            scope: b"release".to_vec(),
            ..claim()
        },
        GateEvidence {
            producer: None,
            ..claim()
        },
        GateEvidence {
            policy_version: Some(41),
            ..claim()
        },
    ] {
        assert_eq!(inclusion(&changed), EvidenceCoverage::EvidenceUnavailable);
    }
}

fn grant_merge(home: &Home<Builds>, actor: &worth_query_host::Session<Builds>) {
    for (label, target) in [
        (b"branch", GrantTarget::Branch(MAIN)),
        (b"public", GrantTarget::Scope(crate::suite::fixture::PUBLIC)),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label),
                actor.principal(),
                Rights::of(&[Ability::Merge, BuildAbility::Override.ability()]),
                target,
            ))
        })
        .map(|_| ())
        .expect("authority");
    }
}

fn verify(
    coverage: &worth_query_ops::Coverage<'_>,
    expected: ExpectedInterval,
    key: [u8; 32],
    [first, last]: [[u8; 64]; 2],
) -> worth_devtools::VerifiedHistory {
    let start = coverage
        .anchor_request(None, expected.base_lsn, A, None)
        .expect("start");
    let end = coverage
        .anchor_request(Some(&start), expected.last_lsn, A, None)
        .expect("end");
    let anchors = vec![
        SignedAnchor {
            request: start,
            signatures: vec![first],
        },
        SignedAnchor {
            request: end,
            signatures: vec![last],
        },
    ];
    let mut bytes = Vec::new();
    coverage
        .export_audit(
            AuditInterval {
                anchors,
                rollovers: vec![],
            },
            &mut bytes,
        )
        .expect("export");
    let mut pins = TrustedAuditPolicy::default();
    pins.pin(A, key).expect("pin");
    AuditVerifier::new(pins, RecoveryLimits::default())
        .verify(&mut bytes.as_slice(), expected)
        .expect("verified")
}
