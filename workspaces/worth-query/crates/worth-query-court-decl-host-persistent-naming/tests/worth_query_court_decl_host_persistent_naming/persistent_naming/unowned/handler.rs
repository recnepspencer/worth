//! The split operation writes the two producer-owned badges.

use super::*;

pub(super) struct SplitHandler;
impl OperationHandler<Schema, SplitBinding> for SplitHandler {
    fn decide(
        &self,
        input: &SplitIntent,
        reader: &mut DecisionReader<'_, '_, '_, Schema, SplitBinding>,
    ) -> Result<
        Option<(
            WorthQueryInvariantMutationTarget<Schema, Badge>,
            WorthQueryName<Badge>,
        )>,
        HandlerFailure<Denied>,
    > {
        let result = (|| {
            if input.phase == 0 {
                let base =
                    reader.resolve_entity(BadgeFactsRow::select_badgekey(), "base".to_owned())?;
                let name = reader
                    .reader()
                    .name_of(&base)
                    .map_err(HandlerExecutionDenial::new)?;
                *HELD_BADGE.lock().unwrap() = Some(name);
                return Ok(Some((reader.mutation_target(&base)?, name)));
            }
            let held = HELD_BADGE
                .lock()
                .unwrap()
                .expect("phase 0 stored base name");
            match reader
                .reader()
                .resolve(&held, &NameSelection::Exact)
                .map_err(HandlerExecutionDenial::new)?
            {
                Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::Ambiguous {
                    candidates,
                })) => {
                    let summary = candidates
                        .iter()
                        .map(|candidate| {
                            let owners: &[WorthQueryInvariantEntityIdentity<
                                Schema,
                                NoNameOwner,
                            >] = candidate.owners();
                            (candidate.name(), owners.len())
                        })
                        .collect();
                    *OBSERVED_OWNERS.lock().unwrap() = Some(summary);
                    Ok(None)
                }
                other => Err(HandlerExecutionDenial::new(std::io::Error::other(format!(
                    "expected Ambiguous for split Unowned badge, got {other:?}"
                )))),
            }
        })();
        match result {
            Ok(Some(decision)) => Ok(Some(decision)),
            Ok(None) => Err(HandlerFailure::Domain(Denied("ambiguous".into()))),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        _: &SplitIntent,
        decision: Option<(
            WorthQueryInvariantMutationTarget<Schema, Badge>,
            WorthQueryName<Badge>,
        )>,
        writer: &mut CandidateWriter<'_, Schema, SplitBinding>,
    ) -> Result<Done, HandlerFailure<Denied>> {
        let Some((base, base_name)) = decision else {
            return Ok(Done);
        };
        let result = (|| -> Result<(), WorthQueryApplicationAttemptDenial> {
            let base_ref = writer.projected_entity(&base)?;
            let mut mk = |key: &str, val: u64| -> Result<_, WorthQueryApplicationAttemptDenial> {
                let e = writer.create_entity_in_context(
                    &base_ref,
                    entity(Storage, Badge),
                    WorthQueryApplicationEntityKey::new(key).unwrap(),
                )?;
                writer.initialize_field(&e, BadgeFactsRow::select_badgekey(), key.to_owned())?;
                writer.initialize_field(&e, BadgeFactsRow::select_badgevalue(), val)?;
                Ok(e)
            };
            let (p1, p2) = (mk("p1", 1)?, mk("p2", 2)?);
            writer.delete_entity(entity(Storage, Badge), &base_ref)?;
            let occ = OccurrencePath::root("occ:split").expect("valid occurrence path");
            writer.split_entity_name(
                base_name,
                vec![
                    (
                        &p1,
                        WorthQueryOutputBirth::of_role(&occ, BadgeRole::Piece)
                            .with_discriminator(&BadgeSide { side: 1 }),
                    ),
                    (
                        &p2,
                        WorthQueryOutputBirth::of_role(&occ, BadgeRole::Piece)
                            .with_discriminator(&BadgeSide { side: 2 }),
                    ),
                ],
            )
        })();
        match result {
            Ok(()) => Ok(Done),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
