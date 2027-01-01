use super::{home, only_face, Drawing, Measure, NewPart, Part};
use worth::platform::{BranchGateDecl, PolicyGate, WorthGate};
use worth::prelude::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "cad.waiver")]
pub enum Waiver {
    Split,
    StageLimit,
}

#[gate(name = "cad.no_split", on = Part, reasons("split"), bypassable_by = Waiver::Split)]
pub fn no_split(_: &Landing, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
    for row in rows.iter() {
        if row.exists() && row.get(Part::STAGE)? == 2 {
            return Err(Violation::with_subject("split", row.id()));
        }
    }
    Ok(())
}

pub struct StageLimit<const MAX: u64>;

impl<const MAX: u64> WorthGate for StageLimit<MAX> {
    const NAME: &'static str = "cad.stage_limit";
    const REASONS: &'static [&'static str] = &["stage_limit"];
    type Entity = Part;

    fn prepare_scope(_: &Landing) -> Scope<Part> {
        Scope::changed()
    }

    fn check(_: &Landing, _: &Scope<Part>, rows: ScopeRows<'_, Part>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.exists() && row.get(Part::STAGE)? > MAX {
                return Err(Violation::with_subject("stage_limit", row.id()));
            }
        }
        Ok(())
    }
}

impl<const MAX: u64> PolicyGate for StageLimit<MAX> {
    const GATE: BranchGateDecl =
        BranchGateDecl::of::<Self>().bypassable_by(Waiver::StageLimit.id());
}

#[derive(WorthPolicy)]
#[worth(name = "cad.clean", gates(AllFollows, NoSplit, StageLimit<3>))]
pub struct Clean;

#[derive(WorthBranch)]
#[worth(name = "release", policy = Clean)]
pub struct ReleaseBranch;

#[role(
    name = "cad.split_reviewer",
    main(Enter, Commit, Read, Write, Fork, Waiver::Split),
    Part(Read, Write),
    Drawing(Read, Write)
)]
pub struct SplitReviewer;

#[role(
    name = "cad.stage_reviewer",
    main(Enter, Commit, Read, Write, Fork, Waiver::StageLimit),
    Part(Read, Write)
)]
pub struct StageReviewer;

#[test]
fn a_branch_waiver_only_overrides_its_own_gate() -> Result<(), Box<dyn std::error::Error>> {
    let home = home()?;
    let split = home.session(home.enroll("split", SplitReviewer)?)?;
    let stage = home.session(home.enroll("stage", StageReviewer)?)?;
    let release = split.branches().create("release")?;
    split.branches().switch(release)?;
    stage.branches().switch(release)?;

    let part = split.act(Part::insert(NewPart { stage: 0 }))?;
    split.act(Part::edit(part).stage(1))?;
    for (value, gate, denied, allowed) in [
        (2, NoSplit::GATE, &stage, &split),
        (4, StageLimit::<3>::GATE, &split, &stage),
    ] {
        let before = denied.branch_head()?;
        let err = denied
            .act(Part::edit(part).stage(value))
            .err()
            .ok_or("waived the wrong gate")?;
        assert_eq!(err.gate().map(|g| g.gate()), Some(gate.id()), "{err:?}");
        assert_eq!(denied.branch_head()?, before);
        allowed.act(Part::edit(part).stage(value))?;
        assert_eq!(allowed.pin()?.row(part)?.stage, value);
        let log = allowed.history().commit_log(None, 1)?;
        assert_eq!(
            log.records().first().ok_or("missing commit")?.bypassed(),
            [gate.id()]
        );
    }

    Ok(())
}

#[test]
fn a_split_waiver_cannot_publish_a_broken_pick() -> Result<(), Box<dyn std::error::Error>> {
    let home = home()?;
    let split = home.session(home.enroll("split", SplitReviewer)?)?;
    let release = split.branches().create("release")?;
    split.branches().switch(release)?;
    let picked = split.act(Part::insert(NewPart { stage: 0 }))?;
    let pin = split.pin()?;
    split.act(Measure {
        part: picked,
        face: pin.follow(only_face(&pin)?)?,
    })?;
    split.act(Part::edit(picked).stage(1))?;
    let err = split
        .act(Part::edit(picked).stage(2))
        .err()
        .ok_or("waived a broken pick")?;
    assert_eq!(err.spec().gate_reason, Some("broken_reference"));
    assert_eq!(err.gate().map(|g| g.gate()), Some(AllFollows::GATE.id()));
    assert_eq!(split.pin()?.row(picked)?.stage, 1);
    Ok(())
}
