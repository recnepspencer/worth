use worth_query_decl::{
    __DerivedFieldMarker, decode_admitted, encode_column, CheckVerdict, DecodeBudget, Detailed,
    FormulaCause, NoRefusal, ProducerRefusal, SettledProducer, StoredField, ValueError, Verdict,
    WorthBinaryValue, WorthCheck, WorthProducer, WorthSchema,
};

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "bank.hold_refusal")]
enum HoldRefusal {
    #[worth(say = "the account is missing")]
    AccountMissing,
    #[worth(say = "the hold of {usd_cents} cents exceeds {limit}")]
    AboveLimit { usd_cents: i64, limit: u32 },
}

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
struct Account {
    pub total: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "bank.hold", evaluation = fresh, reads(Account::TOTAL), output = i64, refusal = HoldRefusal)]
struct Hold;

#[derive(WorthProducer)]
#[worth(producer = "bank.total", evaluation = fresh, reads(Account::TOTAL), output = i64)]
struct Total;

#[test]
fn producers_name_their_refusal_or_cannot_refuse() {
    fn requires<W: WorthProducer<Refusal = R>, R: ProducerRefusal>() {}
    requires::<Hold, HoldRefusal>();
    requires::<Total, NoRefusal>();
    let mut bytes = NoRefusal::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    bytes.push(0);
    assert!(matches!(
        decode_admitted::<NoRefusal>(&bytes, DecodeBudget::STORED),
        Err(ValueError::NonCanonical { .. })
    ));
}

#[test]
fn refusals_encode_evidence_in_declaration_order_and_format_only_for_display() {
    let refusal = HoldRefusal::AboveLimit {
        usd_cents: 300,
        limit: 200,
    };
    assert_eq!(refusal.to_string(), "the hold of 300 cents exceeds 200");
    assert_eq!(
        HoldRefusal::AccountMissing.to_string(),
        "the account is missing"
    );
    let mut bytes = encode_column(&refusal).unwrap().into_vec();
    assert_eq!(&bytes[8..], &[1, 0, 44, 1, 0, 0, 0, 0, 0, 0, 200, 0, 0, 0]);
    assert_eq!(
        decode_admitted::<HoldRefusal>(&bytes, DecodeBudget::STORED).unwrap(),
        refusal
    );
    bytes[8] = 2;
    assert!(matches!(
        decode_admitted::<HoldRefusal>(&bytes, DecodeBudget::STORED),
        Err(ValueError::UnknownTag { tag: 2 })
    ));
}

#[test]
fn completed_checks_preserve_evidence_and_reject_other_layouts() {
    type Check = Verdict<u32, HoldRefusal>;
    for (tag, verdict) in [
        (0, Check::Proved(42)),
        (1, Check::Refuted(HoldRefusal::AccountMissing)),
        (2, Check::Undecided(HoldRefusal::AccountMissing)),
        (3, Check::NotApplicable),
    ] {
        let mut bytes = encode_column(&verdict).unwrap().into_vec();
        assert_eq!(bytes[8], tag);
        assert_eq!(
            decode_admitted::<Check>(&bytes, DecodeBudget::STORED).unwrap(),
            verdict
        );
        assert!(
            decode_admitted::<Verdict<i32, HoldRefusal>>(&bytes, DecodeBudget::STORED).is_err()
        );
        assert!(decode_admitted::<Verdict<u32, NoRefusal>>(&bytes, DecodeBudget::STORED).is_err());
        bytes[8] = 4;
        assert!(matches!(
            decode_admitted::<Check>(&bytes, DecodeBudget::STORED),
            Err(ValueError::UnknownTag { tag: 4 })
        ));
    }
}

#[test]
fn verdict_never_launders_to_pass() {
    use CheckVerdict::{Fail, NotApplicable, NotRun, Pass, Stopped, Undecided};
    let states = [NotApplicable, Pass, NotRun, Stopped, Undecided, Fail];
    let matrix = [
        [NotApplicable, Pass, NotRun, Stopped, Undecided, Fail],
        [Pass, Pass, NotRun, Stopped, Undecided, Fail],
        [NotRun, NotRun, NotRun, Stopped, Undecided, Fail],
        [Stopped, Stopped, Stopped, Stopped, Undecided, Fail],
        [Undecided, Undecided, Undecided, Undecided, Undecided, Fail],
        [Fail; 6],
    ];
    assert_eq!(CheckVerdict::default(), NotRun);
    for (left, row) in states.into_iter().zip(matrix) {
        for (right, expected) in states.into_iter().zip(row) {
            assert_eq!(left.worst(right), expected);
            assert_eq!(left.max(right), expected);
        }
    }
    let answers = [
        Verdict::Proved(1),
        Verdict::Refuted(2),
        Verdict::Undecided(3),
        Verdict::NotApplicable,
    ];
    for (answer, expected) in answers.iter().zip([Pass, Fail, Undecided, NotApplicable]) {
        assert_eq!(CheckVerdict::from_verdict(answer), expected);
        assert_eq!(CheckVerdict::from_disclosed(Some(answer)), expected);
    }
    // Every fold is as bad as its worst member, and an empty one proves
    // nothing. Only checks that ran can conclude Pass.
    assert_eq!(CheckVerdict::worst_of([]), NotRun);
    assert_eq!(
        CheckVerdict::worst_of([NotApplicable, NotApplicable]),
        NotApplicable
    );
    for (left, middle, right) in states
        .into_iter()
        .flat_map(|l| states.map(|m| (l, m)))
        .flat_map(|(l, m)| states.map(|r| (l, m, r)))
    {
        let worst = CheckVerdict::worst_of([left, middle, right]);
        assert_eq!(Some(worst), [left, middle, right].into_iter().max());
    }
    let withheld = CheckVerdict::from_disclosed::<u32, u32>(None);
    assert_eq!(withheld, NotRun);
    assert_ne!(withheld.worst(Pass), Pass);
}

#[test]
fn disclosed_checks_replay_the_proved_vector() {
    let model =
        include_str!("../../../../proofs/lean/composition/stopped_attempt/StoppedAttempt.lean");
    let proved = model
        .split_once("def checkVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(", ")
        .map(|n| n.parse::<u8>().unwrap());
    let answers = [
        Some(Verdict::Proved(7)),
        Some(Verdict::Refuted(9)),
        Some(Verdict::Undecided(9)),
        Some(Verdict::NotApplicable),
        None,
    ];
    let actual = answers.map(|v| match CheckVerdict::from_disclosed(v.as_ref()) {
        CheckVerdict::NotApplicable => 0,
        CheckVerdict::Pass => 1,
        CheckVerdict::NotRun => 2,
        CheckVerdict::Stopped => 3,
        CheckVerdict::Undecided => 4,
        CheckVerdict::Fail => 5,
    });
    assert_eq!(actual.as_slice(), proved.collect::<Vec<_>>());
}

#[derive(WorthProducer)]
#[worth(producer = "bank.covered", subject = Account, check(pass = i64, fail = HoldRefusal), reads(Account::TOTAL))]
struct Covered;

#[test]
fn a_check_stores_its_verdict_and_refuses_with_its_reason() {
    fn stored<W>()
    where
        W: WorthCheck<Pass = i64, Refusal = HoldRefusal, Subject = Account>
            + SettledProducer<Output = Verdict<i64, HoldRefusal>>,
    {
    }
    stored::<Covered>();
    assert!(Covered::PRODUCER.is_required());
    assert_eq!(
        Covered::PRODUCER.output(),
        Verdict::<i64, HoldRefusal>::FINGERPRINT
    );
}

/// Evidence keeps the storage facts of both of its sides, so a verdict
/// cannot smuggle a reference or opaque bytes into a structural row.
#[test]
fn a_verdict_is_classified_by_its_proof_and_its_reason() {
    use worth_query_decl::{__DerivedKind, EntityRef, InlineBytes, References, Structural};
    fn structural<T: __DerivedFieldMarker>() -> bool {
        <T::Storage as __DerivedKind>::NESTED
    }
    const fn references<T: __DerivedFieldMarker>() -> References {
        T::CONTENT.references
    }
    fn nested<T: __DerivedFieldMarker<Storage = Structural>>() {}
    nested::<Verdict<i64, u8>>();
    assert!(structural::<Verdict<i64, u32>>());
    assert!(!structural::<Verdict<InlineBytes<8>, u32>>());
    assert!(!structural::<Verdict<u32, InlineBytes<8>>>());
    assert!(!structural::<Verdict<u32, EntityRef<Account>>>());
    assert_eq!(references::<Verdict<i64, HoldRefusal>>(), References::None);
    assert_eq!(
        references::<Verdict<EntityRef<Account>, u32>>(),
        References::Entities
    );
    assert_eq!(
        references::<Verdict<u32, EntityRef<Account>>>(),
        References::Entities
    );
    fn field<T: StoredField>() {}
    field::<Detailed<Verdict<i64, HoldRefusal>, HoldRefusal>>();
}

#[test]
fn formula_causes_keep_their_wire_tags() {
    use FormulaCause::*;
    let causes = [
        NotAdmitted,
        Cycle,
        AbsentOperand,
        DivisionByZero,
        Overflow,
        OutsideDomain,
        OutOfBounds,
        ResourceExceeded,
        WrongKind,
    ];
    for (tag, cause) in (0u8..).zip(causes) {
        let mut bytes = encode_column(&cause).unwrap().into_vec();
        assert_eq!(&bytes[8..], &[tag]);
        assert_eq!(
            decode_admitted::<FormulaCause>(&bytes, DecodeBudget::STORED).unwrap(),
            cause
        );
        bytes[8] = 9;
        assert!(decode_admitted::<FormulaCause>(&bytes, DecodeBudget::STORED).is_err());
    }
}
