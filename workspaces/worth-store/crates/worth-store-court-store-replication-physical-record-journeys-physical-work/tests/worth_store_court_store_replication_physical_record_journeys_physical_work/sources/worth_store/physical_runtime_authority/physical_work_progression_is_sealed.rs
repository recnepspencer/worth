use worth_store::physical_runtime::{
    AdmittedPhysicalWork, PhysicalWorkIntent, ReadyPhysicalWork, ResourceAdmittedPhysicalWork,
};

fn forge_admission(intent: PhysicalWorkIntent) {
    let _admitted = AdmittedPhysicalWork { intent };
}

fn splice_undispatched_work(ready: ReadyPhysicalWork) {
    let _resource_admitted = ResourceAdmittedPhysicalWork { ready };
}

fn main() {}
