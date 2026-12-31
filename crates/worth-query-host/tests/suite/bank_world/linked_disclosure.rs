//! The existence of a bound edge discloses the field holding its endpoint.
use crate::suite::fixture::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{Acted, Error, Home, RamDisk, RamMedia, Run, Session, SnapshotRead};

#[derive(WorthSchema)]
#[worth(entity = "clinic.patient")]
pub struct Patient {
    number: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "clinic.diagnosis", disclosed_with = Patient)]
pub struct Diagnosis {
    patient: EntityRef<Patient>,
    code: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "clinic.visit", disclosed_with = Patient)]
pub struct Visit {
    patient: EntityRef<Patient>,
    #[worth(link = DiagnosedAs, sensitive)]
    diagnosis: Option<EntityRef<Diagnosis>>,
}

#[derive(WorthSchema)]
#[worth(relation = "clinic.diagnosed_as", from = Visit, to = Diagnosis, max_out = 1, on_delete = block)]
pub struct DiagnosedAs;

#[derive(WorthAction)]
#[worth(action = "clinic.record", writes(Patient, Diagnosis, Visit))]
pub struct Record {}

#[derive(WorthProducer)]
#[worth(producer = "clinic.diagnosed", subject = Visit, output = bool, outgoing(DiagnosedAs))]
pub struct Diagnosed;

#[derive(worth_query_decl::WorthReads)]
#[worth(outgoing(DiagnosedAs))]
pub struct AttemptClaims;
type Attempt = crate::suite::Unlisted<AttemptClaims>;

#[derive(WorthProducer)]
#[worth(includes(Attempt), producer = "clinic.listed", subject = Visit, output = bool, reads(Diagnosis::CODE))]
pub struct Listed;

worth_program! {
    pub struct Clinic;
    name: "clinic",
    entities: [Patient, Diagnosis, Visit],
    relations: [DiagnosedAs],
    actions: [Record],
    producers: [Diagnosed, Listed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn clinic(undeclared: bool) -> Home<Clinic> {
    Home::<Clinic>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Diagnosed>(|reads, visit| Ok(!reads.outgoing::<DiagnosedAs>(visit)?.is_empty()))
        .produce::<Listed>(move |reads, visit| {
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
    s.act::<Record, _>(Run::Fresh, s.principal(), None, |draft| {
        let patient = draft.insert(Patient { number: 1 })?;
        let diagnosis = draft.insert(Diagnosis { patient, code: 9 })?;
        draft.insert(Visit {
            patient,
            diagnosis: Some(diagnosis),
        })
    })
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
        doctor.pin().unwrap().produced::<Diagnosed>(id).unwrap(),
        Some(true)
    );
    let pin = clerk.pin().unwrap();
    assert_eq!(pin.produced::<Listed>(id).unwrap(), Some(true));
    let result = pin.produced::<Diagnosed>(id);
    assert!(
        matches!(
            result,
            Err(Error::Withheld {
                field: "clinic.diagnosed"
            })
        ),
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
            Err(Error::ProducerDefect {
                defect: worth_query_host::ProducerDefect::Undeclared,
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(before, doctor.pin().unwrap().commit());
}
