//! The existence of a bound edge discloses the field holding its endpoint.
use crate::suite::fixture::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
};
use worth_query_host::{Acted, Error, Home, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "clinic.patient")]
pub struct Patient {
    number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "clinic.diagnosis", disclosed_with = Patient)]
pub struct Diagnosis {
    patient: EntityRef<Patient>,
    code: u64,
}

#[derive(WorthEntity)]
#[worth(name = "clinic.visit", disclosed_with = Patient)]
pub struct Visit {
    patient: EntityRef<Patient>,
    #[worth(link = DiagnosedAs, sensitive)]
    diagnosis: Option<EntityRef<Diagnosis>>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "clinic.diagnosed_as", from = Visit, to = Diagnosis, max_out = 1, on_delete = block)]
pub struct DiagnosedAs;

#[derive(WorthProducer)]
#[worth(name = "clinic.diagnosed", subject = Visit, output = bool, outgoing(DiagnosedAs))]
pub struct Diagnosed;

#[derive(worth_query_decl::WorthReads)]
#[worth(outgoing(DiagnosedAs))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), name = "clinic.listed", subject = Visit, output = bool, reads(Diagnosis::CODE))]
pub struct Listed;

#[worth_query_host::action(name = "clinic.act_record", writes(Patient, Diagnosis, Visit))]
pub fn act_record(
    draft: &mut worth_query_host::Draft<'_, Clinic, ActRecord>,
) -> Result<worth_query_decl::EntityRef<Visit>, worth_query_host::Error> {
    let patient = draft.insert(Patient { number: 1 })?;
    let diagnosis = draft.insert(Diagnosis { patient, code: 9 })?;
    draft.insert(Visit {
        patient,
        diagnosis: Some(diagnosis),
    })
}

worth_program! {
    pub struct Clinic;
    name: "clinic",
    declare: [Patient, Diagnosis, Visit, Diagnosed, Listed, DiagnosedAs, ActRecord],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn clinic(undeclared: bool) -> Home<Clinic> {
    worth_query_open::HomeBuilder::<Clinic>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Diagnosed>(|reads, visit| {
            Ok(!reads.outgoing::<DiagnosedAs>(visit)?.is_empty())
        })
        .bind_producer::<Listed>(move |reads, visit| {
            if undeclared {
                let _caught = reads.scoped::<Attempt>().outgoing::<DiagnosedAs>(visit);
            }
            Ok(true)
        })
        .open()
        .unwrap()
        .0
}

fn record(s: &Session<Clinic>) -> Result<EntityRef<Visit>, Error> {
    s.act(Run::fresh(ActRecord {}))
        .and_then(Acted::executed)
        .map(|(id, _)| id)
}

#[test]
fn a_sensitive_link_gates_the_output_even_when_only_edge_existence_is_read() {
    let home = clinic(false);
    let doctor = home.session(principal(&home, "doctor", EDITOR)).unwrap();
    let clerk = home.session(principal(&home, "clerk", VIEWER)).unwrap();
    let id = record(&doctor).unwrap();
    assert_eq!(
        doctor.pin().unwrap().output::<Diagnosed>(id).unwrap(),
        Some(true)
    );
    let pin = clerk.pin().unwrap();
    assert_eq!(pin.output::<Listed>(id).unwrap(), Some(true));
    let result = pin.output::<Diagnosed>(id);
    assert!(
        matches!(
            result,
            Err(ref __e) if __e.code() == "HOST_WITHHELD"),
        "{result:?}"
    );
}

#[test]
fn reading_both_endpoints_does_not_grant_adjacency_even_when_the_error_is_caught() {
    let home = clinic(true);
    let doctor = home.session(principal(&home, "doctor", EDITOR)).unwrap();
    let before = doctor.pin().unwrap().commit();
    let result = record(&doctor);
    assert!(
        matches!(
            result,
            Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}"
    );
    assert_eq!(before, doctor.pin().unwrap().commit());
}
