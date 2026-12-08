//! Native Store fixtures use a stable installed binding subject for physical lifecycle tests.
use worth_foundational::facade::{
    ApplicationHomeBinding, HomeProgramBinding, InstalledApplicationHomeBinding,
};
use worth_foundational_identities::facade::CanonicalDigestId;

pub(crate) fn installed_binding() -> InstalledApplicationHomeBinding {
    let selected = HomeProgramBinding::new("store.fixture".into(), CanonicalDigestId::new([3; 32]));
    let binding = ApplicationHomeBinding::new(
        CanonicalDigestId::new([1; 32]),
        CanonicalDigestId::new([2; 32]),
        selected.clone(),
        vec![selected],
    )
    .unwrap();
    // These fixtures exercise physical Store custody, below installation.
    InstalledApplicationHomeBinding::seal_installed_home_binding(binding, Box::new([]))
}

pub(super) fn request(location: &std::path::Path) -> crate::ApplicationHomeRequest {
    request_with_build(
        location,
        worth_foundational::facade::ApplicationBuildIdentity::parse(
            "11111111-1111-4111-8111-111111111111",
        )
        .unwrap(),
    )
}

pub(super) fn request_with_build(
    location: &std::path::Path,
    build: worth_foundational::facade::ApplicationBuildIdentity,
) -> crate::ApplicationHomeRequest {
    let binding = installed_binding();
    crate::ApplicationHomeRequest::new(
        location.into(),
        super::native_schema::definition(),
        binding,
        build,
    )
}
