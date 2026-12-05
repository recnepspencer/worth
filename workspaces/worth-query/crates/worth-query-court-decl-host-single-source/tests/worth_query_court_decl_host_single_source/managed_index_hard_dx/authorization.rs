//! The stock-index court grants asset mutations to its admitted operators.
use super::{CreateAssetOp, DeleteAssetOp, ShopFloorSchema, UpdateAssetOp};
use worth_query_decl::facade::application_schema::{
    fragment::Registration, ApplicationOperationAuthorization, ApplicationSchemaDeclarationBuilder,
    ApplicationSchemaDeclarationDenial, PrincipalOnly,
};

impl ApplicationOperationAuthorization<ShopFloorSchema> for CreateAssetOp {
    type Mode = PrincipalOnly;
}

impl ApplicationOperationAuthorization<ShopFloorSchema> for UpdateAssetOp {
    type Mode = PrincipalOnly;
}

impl ApplicationOperationAuthorization<ShopFloorSchema> for DeleteAssetOp {
    type Mode = PrincipalOnly;
}

pub struct AssetMutationAuthorization;

impl Registration<ShopFloorSchema> for AssetMutationAuthorization {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<ShopFloorSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<ShopFloorSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .operation_requires_principal(CreateAssetOp::reference())
            .operation_requires_principal(UpdateAssetOp::reference())
            .operation_requires_principal(DeleteAssetOp::reference()))
    }
}
