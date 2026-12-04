//! Extract only the actual typed successor after the caller's exact join.

use super::super::WorthQueryOutputDemandDenialKind;
use super::*;

const FAMILY_SUBJECT: &str = "required successor family differs from caller demand";

impl<Schema> RequiredFreshProgress<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// A denial returns the same move-only Progress and its live Interest.
    /// The caller completes its Ready and registry joins before invoking this.
    pub fn into_typed_admitted<Family>(
        mut self,
    ) -> Result<WorthQueryAdmittedOutputDemand<Schema, Family>, (Self, WorthQueryOutputDemandDenial)>
    where
        Family: WorthQueryProducerOutputFamily<Schema> + 'static,
        WorthQueryAdmittedOutputDemand<Schema, Family>: Send,
    {
        let demand = if self.outcome.is_none() {
            let successor: &mut dyn Any = self.successor.as_mut();
            successor
                .downcast_mut::<TypedRequiredSuccessor<Schema, Family>>()
                .and_then(|typed| typed.demand.take())
        } else {
            None
        };
        demand.ok_or_else(|| {
            let stop = WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignDemand,
                FAMILY_SUBJECT,
            );
            (self, stop)
        })
    }
}

impl<Schema> RequiredContinuations<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// Promote only the last installed successor of this caller's exact
    /// predecessor Ready, or of a successor on the caller's own refresh line
    /// of this wave (`continues_caller`). Every fallible authority check
    /// precedes the pop; a refused typed extraction restores the same
    /// move-only Progress.
    pub fn promote_caller_successor<Family>(
        &mut self,
        registry: &WorthQueryOutputDemandRegistry,
        caller_ready: &SelectedReadyReadmission,
        selected_ready: &SelectedReadyReadmission,
        continues_caller: bool,
    ) -> Result<Option<WorthQueryAdmittedOutputDemand<Schema, Family>>, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema> + 'static,
        WorthQueryAdmittedOutputDemand<Schema, Family>: Send,
    {
        let Some(progress) = self.entries.last() else {
            return Ok(None);
        };
        if !progress.is_family::<Family>() {
            return Ok(None);
        }
        // A caller successor that cannot be certified is refreshed again on
        // this wave, and the newer refresh ends the older one's custody. Its
        // predecessor is then that earlier successor, which the wave reached
        // only through the caller's exact Ready.
        if !continues_caller && !progress.predecessor().same_ready_cell(caller_ready)? {
            return Ok(None);
        }
        if !registry.required_successor_is_live(caller_ready, progress.interest())? {
            return Ok(None);
        }
        if !selected_ready.matches_interest(progress.interest())? {
            return Ok(None);
        }
        progress.successor.validate_for_current_handoff()?;

        if !progress.successor.continuations_empty() {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignDemand,
                "",
            ));
        }
        let progress = self
            .entries
            .pop()
            .expect("checked last installed required successor");
        let typed = match progress.into_typed_admitted::<Family>() {
            Ok(typed) => typed,
            Err((progress, denial)) => {
                self.entries.push(progress);
                return Err(denial);
            }
        };
        debug_assert!(typed.required_continuations.entries.is_empty());
        debug_assert!(typed.required_continuations.requested.is_empty());
        Ok(Some(typed))
    }
}
