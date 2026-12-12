mod movements;
use super::{plan, A};
use crate::suite::fixture::{config, owner, text, TempDir};
use worth_devtools::{
    AuditVerifier, EvidenceCoverage, ExpectedInterval, GateEvidence, TrustedAuditPolicy,
};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, BranchGateDecl, BranchPolicyDecl, Landing,
    RebacPolicy, ScopeSelect, WorthAbilities, WorthAction, WorthBranch, WorthBranchPolicy,
    WorthSchema,
};
use worth_query_host::{
    Ability, Acted, AuditInterval, BackupArchive, CommitId, Grant, GrantTarget, Home, RamDisk,
    RamMedia, RecordedAccount, RecoveryLimits, Resolutions, Rights, Run, SignedAnchor, Value, MAIN,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "build.abilities")]
#[repr(u8)]
pub enum BuildAbility {
    Override = 1,
}

#[derive(WorthSchema)]
#[worth(entity = "build.result")]
pub struct Build {
    pub evidence: BoundedString<192>,
    pub status: i64,
}
#[derive(WorthAction)]
#[worth(action = "build.record", writes(Build))]
pub struct Record {}
fn whole(_: &Landing) -> ScopeSelect {
    ScopeSelect::Table
}
const CHECK: BranchGateDecl =
    BranchGateDecl::expression::<Build>("build.check", whole, "status >= 0")
        .bypassable_by(BuildAbility::Override.slot());
pub struct Policy;
impl WorthBranchPolicy for Policy {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("build.policy", &[CHECK], &[]);
}
#[derive(WorthBranch)]
#[worth(branch="main",policy=Policy)]
pub struct Main;
worth_program! {
 pub struct Builds; name:"build",entities:[Build],actions:[Record],abilities:[BuildAbility],
 branches:[Main],policies:[Policy],authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn audit_preserves_real_gate_bypass_and_scoped_ci_write() {
    let dir = TempDir::new("claims");
    let home = Home::<Builds>::open(RamMedia::new(&RamDisk::new()), config())
        .expect("home")
        .0;
    let actor = owner(&home);
    grant_merge(&home, &actor);
    let mut dst = BackupArchive::create(&dir.0).expect("archive");
    let storage = home.storage();
    let base = storage.start_archive(&mut dst, plan()).expect("base");
    storage.activate_archive(&base).expect("activation");
    let commit = || actor.pin().expect("pin").commit();
    let write = |note: &str, status| {
        actor
            .act::<Record, _>(Run::Fresh, actor.principal(), None, |w| {
                w.insert(Build {
                    evidence: text(note),
                    status,
                })
            })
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
    let resolutions = Resolutions::new();
    let digest = branches
        .preview_merge(source, &resolutions)
        .expect("preview")
        .digest();
    branches
        .merge_branch(source, &resolutions, Some(digest), None)
        .expect("land");
    write("waived", -1);
    let tip = storage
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
    let gov = home.governance();
    for (label, target) in [
        (b"branch", GrantTarget::Branch(MAIN)),
        (b"public", GrantTarget::Scope(crate::suite::fixture::PUBLIC)),
    ] {
        gov.grant(&Grant::allow(
            gov.grant_id(label),
            actor.principal(),
            Rights::of(&[Ability::Merge, BuildAbility::Override.ability()]),
            target,
        ))
        .expect("authority");
    }
}

fn verify(
    coverage: &worth_query_host::Coverage<'_>,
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
