//! Runtime fixtures with a committed lifecycle aspect on faces.

use worth_foundational::facade::{
    aspects, AspectBinding, AspectIdentity, AspectKey, ScalarAspectType,
};
use worth_relational::facade::config::{CascadeDeletePolicy, RelationalRuntimeProfile};
use worth_relational::facade::runtime::{RelationalRuntime, RelationalRuntimeApi};
use worth_relational::facade::schema::DeclaredAspectContractBinding;

/// The CAD runtime whose faces declare a lifecycle aspect, so every face
/// birth and retirement publishes a patch item a selection can hold.
pub fn lifecycle_face_runtime() -> RelationalRuntime {
    runtime_over(
        crate::naming_execution_fixture::cad_schema_registry_with_face_aspects(
            vec![lifecycle_aspect()],
            CascadeDeletePolicy::CascadeDeleteRelations,
        ),
    )
}

/// The same kinds with no persistent name scheme installed.
pub fn nameless_lifecycle_face_runtime() -> RelationalRuntime {
    runtime_over(crate::naming_execution_fixture::cad_kind_registry(
        vec![lifecycle_aspect()],
        CascadeDeletePolicy::CascadeDeleteRelations,
    ))
}

fn lifecycle_aspect() -> DeclaredAspectContractBinding {
    DeclaredAspectContractBinding {
        binding: AspectBinding::LifecycleTransition,
        contract: aspects()
            .contract()
            .for_key(AspectKey::new("lifecycle").expect("valid aspect key"))
            .identified_by(AspectIdentity(0x11fe_c1c1e))
            .at_revision(aspects().vocabulary().revision(1))
            .scalar(ScalarAspectType::String),
    }
}

fn runtime_over(
    registry: worth_relational::facade::schema::RelationalSchemaRegistry,
) -> RelationalRuntime {
    RelationalRuntimeApi::builder()
        .profile(RelationalRuntimeProfile::CertificationCore)
        .schema_registry(registry)
        .build()
        .expect("valid lifecycle-face runtime")
}
