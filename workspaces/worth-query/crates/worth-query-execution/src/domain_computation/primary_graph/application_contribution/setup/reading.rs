use super::super::super::ordinary_read::{
    WorthQueryReading, WorthQueryReadingMeta, WorthQuerySimpleReading,
};
use super::{
    WorthQueryApplicationContributionSetup, WorthQueryPrimaryGraphInstallationDenial as Denial,
};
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
        self.register_reading(operation, reading)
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
        self.register_reading(operation, reading)
    }

    fn register_reading<R: WorthQueryReadingMeta<S>, Input: 'static>(
        &mut self,
        operation: ApplicationOperationRef<S, R::Operation, Input>,
        reading: R,
    ) -> Result<(), Denial>
    where
        <R::Operation as ApplicationOperationMarkerIdentity<S>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Input>,
    {
        let refused = |cause: &dyn std::fmt::Display| {
            Denial::new(
                super::WorthQueryPrimaryGraphInstallationDenialKind::BindingNotInstalled,
                format!("{}: {cause}", R::IDENTITY),
            )
        };
        let operation = self
            .installed_schema
            .installed_operation(operation)
            .map_err(|cause| refused(&cause))?;
        self.readings
            .register(
                self.installed_schema,
                self.contribution.identity().as_str(),
                &operation,
                reading,
            )
            .map_err(|cause| refused(&cause))
    }
}
