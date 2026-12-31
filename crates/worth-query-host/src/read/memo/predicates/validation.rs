use super::*;

type Operands = Vec<(bool, Vec<Value>)>;

fn parameters(bytes: &[u8]) -> Result<Vec<QueryParam>, Error> {
    let encoded: Operands = decode_admitted(bytes, DecodeBudget::STORED)?;
    Ok(encoded
        .into_iter()
        .map(|(membership, mut values)| {
            if membership {
                QueryParam::In(values)
            } else {
                QueryParam::Scalar(values.pop())
            }
        })
        .collect())
}

pub(in super::super) fn valid(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    old: &ReadView,
    predicates: BTreeMap<Probe<'_>, Vec<&[u8]>>,
) -> Result<bool, Error> {
    if predicates.is_empty() {
        return Ok(true);
    }
    let core = &pinned.core;
    let page = core.config.engine.memo_policy().diff_page_size();
    let views = [old, disclosure.view.as_ref()];
    for (selector, operands) in predicates {
        let unchanged = match selector {
            Probe::Spatial(name, projection) => {
                let index = core.lowered.index(name)?;
                let Some(fields) = index.plan.membership_columns() else {
                    return Ok(false);
                };
                let layout = core.lowered.layout(index.table)?;
                let watch = layout
                    .slots
                    .iter()
                    .filter(|s| match projection {
                        FieldSelection::Whole => true,
                        FieldSelection::Fields(aspects) => aspects.contains(&s.aspect),
                    })
                    .fold(WatchFootprint::new(), |w, slot| {
                        w.with(layout.table, slot.aspect)
                    });
                let regions = operands
                    .into_iter()
                    .map(|bytes| {
                        let probe = if fields.len() == 2 {
                            let (key, area) = decode_admitted(bytes, DecodeBudget::STORED)?;
                            IndexProbe::OverlapsIn(key, area)
                        } else {
                            IndexProbe::Overlaps(decode_admitted(bytes, DecodeBudget::STORED)?)
                        };
                        Predicate::new(name, index.plan, &probe)
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                unaffected(views, page, &watch, (layout, &fields), |row| {
                    regions.iter().any(|region| row.matches(region))
                })?
            }
            Probe::Query(name, _) => {
                let (decl, _) = core.lowered.registered_query(&core.program, name)?;
                let matchers = operands
                    .into_iter()
                    .map(|bytes| {
                        Matcher::on_view(
                            core,
                            decl,
                            &parameters(bytes)?,
                            query::Serves::Page(&[]),
                            (disclosure.posture, disclosure.view.clone()),
                        )
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                let Some(first) = matchers.first() else {
                    continue;
                };
                // All bindings of this query read the same fields. If a filter
                // now fails, let the producer handle that refusal on a miss.
                unaffected(views, page, first.footprint(), first.selection(), |row| {
                    matchers
                        .iter()
                        .any(|m| !matches!(m.admits(row.slots()), Ok(false)))
                })?
            }
        };
        if !unchanged {
            return Ok(false);
        }
    }
    Ok(true)
}

fn unaffected(
    [old, new]: [&ReadView; 2],
    page: std::num::NonZeroUsize,
    watch: &WatchFootprint,
    selection: (&EntityLayout, &[usize]),
    matches: impl Fn(&DisclosedEntity<()>) -> bool,
) -> Result<bool, Error> {
    let mut unaffected = true;
    new.changed_row_pages(old, watch, page.get(), |ids| {
        for view in [old, new] {
            for (row, slots) in disclose_fields(view, selection, &ids)? {
                if matches(&DisclosedEntity::new(row.entity(), slots)) {
                    unaffected = false;
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        Ok::<_, Error>(ControlFlow::Continue(()))
    })?;
    Ok(unaffected)
}

impl super::super::ConfinedCore<'_> {
    pub(super) fn track<T>(
        &self,
        selector: Probe<'_>,
        operands: Vec<u8>,
        answer: Result<T, Error>,
    ) -> Result<T, Error> {
        let mut evidence = self.call.evidence.borrow_mut();
        if answer.is_ok() {
            let pinned = self.snapshot.pinned()?;
            if pinned.records() && !evidence.incomplete {
                evidence.incomplete = super::super::record::predicate(
                    pinned,
                    &mut evidence.session,
                    selector,
                    operands,
                )
                .is_err();
                evidence.account(pinned);
            }
        } else {
            // A handled refusal need not have a valid predicate to replay.
            evidence.incomplete = true;
        }
        answer
    }
}
