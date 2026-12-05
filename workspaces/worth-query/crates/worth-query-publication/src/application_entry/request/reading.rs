//! One installed reading, answered for this request's principal at its branch
//! head.

use super::{super::WorthQueryApplicationReadObservation, WorthQueryApplicationRequest};
use serde::Serialize;
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::primary_graph::{
    WorthQueryInstalledReadingAnswer, WorthQueryReadingDenial, WorthQuerySessionReading,
    WorthQuerySessionReadingDenial, WorthQuerySignalReadingAnswer, WorthQuerySignalReadingRequest,
};
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
    pub fn read_installed_signal<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        root: &<R::Root as RecordSelection>::Value,
        overlay: WorthQuerySignalReadingRequest<'_>,
    ) -> Result<WorthQuerySignalReadingAnswer<R::Value>, WorthQuerySessionReadingDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema, Parameters = ()>,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        let answer = self.application.read_installed_reading::<R>(
            phase,
            self.branch,
            None,
            self.principal,
            self.scope,
            root,
            &(),
            Some(overlay),
        )?;
        match answer {
            WorthQueryInstalledReadingAnswer::Signal(answer) => Ok(answer),
            WorthQueryInstalledReadingAnswer::Plain(_) => Err(
                WorthQuerySessionReadingDenial::Reading(WorthQueryReadingDenial::SignalTopology),
            ),
        }
    }

    /// The answer of reading `R` rooted at `root`.
    pub fn read_installed_reading<R>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        observation: Option<&WorthQueryApplicationReadObservation>,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
        overlay: Option<WorthQuerySignalReadingRequest<'_>>,
    ) -> Result<Arc<R::Value>, WorthQuerySessionReadingDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.application
            .read_installed_reading::<R>(
                phase,
                self.branch,
                observation.map(|observation| observation.retained.as_ref()),
                self.principal,
                self.scope,
                root,
                parameters,
                overlay,
            )
            .map(WorthQueryInstalledReadingAnswer::into_value)
    }
}
