use super::super::super::ordinary_read::{
    WorthQueryFeatureLinksReading, WorthQueryFeatureRefresh, WorthQueryReading,
    WorthQueryReadingMeta, WorthQuerySimpleReading,
};
use super::{
    WorthQueryApplicationContributionSetup, WorthQueryPrimaryGraphInstallationDenial as Denial,
};
use worth_query_declaration::facade::application_program::FeatureKeyValue;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationOperationRef, ApplicationSchema,
    ApplicationStructuredValueBinding,
};

impl<S: ApplicationSchema> WorthQueryApplicationContributionSetup<'_, S> {
    pub fn reading<R: WorthQueryReading<S>, Input: 'static>(
        &mut self,
        operation: ApplicationOperationRef<S, R::Operation, Input>,
        reading: R,
    ) -> Result<(), Denial>
    where
        <R::Operation as ApplicationOperationMarkerIdentity<S>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Input>,
    {
        self.register_reading(operation, reading, R::SIGNAL_TOPOLOGY)
    }

    pub fn simple_reading<R: WorthQuerySimpleReading<S>, Input: 'static>(
        &mut self,
        operation: ApplicationOperationRef<S, R::Operation, Input>,
        reading: R,
    ) -> Result<(), Denial>
    where
        <R::Operation as ApplicationOperationMarkerIdentity<S>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Input>,
    {
        self.register_reading(operation, reading, None)
    }

    /// Lets a session refresh family `F`. Its output reading is registered
    /// with [`Self::reading`].
    pub fn feature_refresh<F: WorthQueryFeatureRefresh<S>>(&mut self) -> Result<(), Denial>
    where
        F::LinksRead: ApplicationOperationMarkerIdentity<
            S,
            InputBinding: ApplicationStructuredValueBinding<Value = ()>,
        >,
        FeatureKeyValue<S, F>: Ord + Clone + Send,
    {
        self.reading(
            ApplicationOperationRef::from_declaration(),
            WorthQueryFeatureLinksReading::<F>::default(),
        )
    }

    fn register_reading<R: WorthQueryReadingMeta<S>, Input: 'static>(
        &mut self,
        operation: ApplicationOperationRef<S, R::Operation, Input>,
        reading: R,
        signal: Option<worth_signal::facade::durability::SignalReadingTopology>,
    ) -> Result<(), Denial>
    where
        <R::Operation as ApplicationOperationMarkerIdentity<S>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Input>,
    {
        use super::WorthQueryPrimaryGraphInstallationDenialKind as Kind;
        use crate::domain_computation::primary_graph::WorthQueryReadingRegistrationDenial as Refused;
        let refused = |kind, cause: &dyn std::fmt::Display| {
            Denial::new(kind, format!("{}: {cause}", R::IDENTITY))
        };
        let operation = self
            .installed_schema
            .installed_operation(operation)
            .map_err(|cause| {
                refused(Kind::BindingNotInstalled, &cause).with_operation_installation_cause(cause)
            })?;
        self.readings
            .register(
                self.installed_schema,
                self.contribution.identity().as_str(),
                &operation,
                reading,
                signal,
            )
            .map_err(|cause| {
                let kind = match cause {
                    Refused::UndisclosedGovernedMemo => Kind::ReadingMemoUndisclosed,
                    _ => Kind::BindingNotInstalled,
                };
                refused(kind, &cause)
            })
    }
}
