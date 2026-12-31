use super::*;
use cad_assembly::quote_bytes;
use worth_query_host::{ExecutionBudget, SnapshotRead};
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

fn quote(
    composed: &Session<ComposedCadApp>,
    flat: &Session<FlatCadApp>,
    body: EntityRef<Body>,
    expected: Disclosed<i64>,
) -> Result<Vec<u8>, Error> {
    let assembly = AssemblyRead::new(composed.pin()?.program_part::<AssemblyPart>());
    assert_eq!(assembly.model().body(body)?.cost, expected);
    let direct = assembly.quote(body)?;
    assert_eq!(direct, assembly.memoized_quote(body)?);
    let pin = flat.pin()?;
    let reference = pin.view(body)?;
    assert_eq!(reference.cost, expected);
    assert_eq!(direct, quote_bytes(reference.radius, reference.cost));
    let all = std::num::NonZeroU64::MAX;
    let stop = CancellationSource::new().token();
    let job = pin.compute_job(ExecutionBudget::bounded(all, all), stop)?;
    let (answer, _) = job.run(|job| job.ask::<Quote>(&body))?;
    let worth_query_decl::Answer::Answered(confined) = answer;
    assert_eq!(direct, confined);
    Ok(direct)
}

#[test]
fn supplier_quotes_are_byte_identical_across_private_costs() -> Result<(), Error> {
    fn world(cost: i64) -> Result<(Vec<u8>, Vec<u8>), Error> {
        let homes = Homes::ram()?;
        let drawing = homes.seed(cost)?;
        let editor = quote(
            &drawing.composed,
            &drawing.flat,
            drawing.body,
            Disclosed::Present(cost),
        )?;
        let rights = &[Ability::Read, Ability::Enter];
        let supplier = quote(
            &enroll(&homes.composed, "supplier", rights)?,
            &enroll(&homes.flat, "supplier", rights)?,
            drawing.body,
            Disclosed::Withheld,
        )?;
        Ok((editor, supplier))
    }
    let (cheap, first) = world(3)?;
    let (expensive, second) = world(99_999)?;
    assert_ne!(cheap, expensive);
    assert_eq!(first, b"radius=4,cost=withheld");
    assert_eq!(first, second);
    Ok(())
}
