use super::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_open::{
    DirectoryMode::{CreateOnly, ExistingOnly},
    ProducerReads,
};
use worth_query_ops::{BackupArchive, BackupReceipt, BackupRequest, OpsHome, RecoveryLimits};

fn backup(
    storage: &worth_query_host::Home<impl worth_query_decl::WorthProgram>,
    path: &Path,
) -> Result<BackupReceipt, Error> {
    let mut archive = BackupArchive::create(path)?;
    OpsHome::new(storage).backup(
        &mut archive,
        BackupRequest {
            attempt: [3; 32],
            deployment: [1; 32],
            limits: RecoveryLimits::default(),
        },
    )
}

fn compare_backups(homes: &Homes, dir: &Path) -> Result<[u8; 32], Error> {
    let composed = backup(&homes.composed, &dir.join("composed"))?;
    let flat = backup(&homes.flat, &dir.join("flat"))?;
    assert_eq!(composed.cut.declarations, flat.cut.declarations);
    assert_eq!(composed.id, flat.id);
    Ok(composed.cut.declarations)
}

#[test]
fn reopen_reuses_stored_layout_and_outputs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cad-composition-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let result = reopen(&dir);
    std::fs::remove_dir_all(dir)?;
    Ok(result?)
}

fn reopen(dir: &Path) -> Result<(), Error> {
    let composed_path = dir.join("composed");
    let flat_path = dir.join("flat");
    let ((actor, body, seat), layout) = {
        let homes = Homes::open(
            HomeBuilder::directory(&composed_path, CreateOnly, config()),
            HomeBuilder::directory(&flat_path, CreateOnly, config()),
        )?;
        let drawing = homes.seed(17)?;
        drawing.resize(5)?;
        drawing.check(5, 15, 10, 5)?;
        let keys = (drawing.composed.principal(), drawing.body, drawing.seat);
        drop(drawing);
        OpsHome::new(&homes.composed).checkpoint()?;
        OpsHome::new(&homes.flat).checkpoint()?;
        let layout = compare_backups(&homes, &dir.join("before"))?;
        homes.composed.close()?;
        homes.flat.close()?;
        (keys, layout)
    };

    // Diagnostic samples start after open. Count the callbacks themselves
    // from before recovery through the first reads in both fresh homes.
    let runs = Arc::new(AtomicUsize::new(0));
    let measurements = runs.clone();
    let measure = move |reads: &mut ProducerReads<'_, Diameter>, id| {
        measurements.fetch_add(1, Ordering::Relaxed);
        diameter(reads, id)
    };
    let fits = runs.clone();
    let fit = move |reads: &mut ProducerReads<'_, Clearance>, id| {
        fits.fetch_add(1, Ordering::Relaxed);
        clearance(reads, id)
    };
    let (composed, composed_report) =
        HomeBuilder::<ComposedCadApp>::directory(composed_path, ExistingOnly, config())
            .bind_part::<ModelPart>(|b| b.bind_producer::<Diameter>(measure.clone()))
            .bind_part::<AssemblyPart>(|b| {
                b.bind_producer::<Clearance>(fit.clone())
                    .bind_recipe::<Quote>(|r, &id| {
                        Ok(cad_assembly::quote_bytes(
                            r.view(id)?.radius,
                            r.part::<ModelPart>().field(id, Body::COST)?,
                        ))
                    })
            })
            .open()?;
    let (flat, flat_report) =
        HomeBuilder::<FlatCadApp>::directory(flat_path, ExistingOnly, config())
            .bind_producer::<Diameter>(measure)
            .bind_producer::<Clearance>(fit)
            .bind_recipe::<Quote>(|reads, &body| {
                Ok(cad_assembly::quote_bytes(
                    reads.view(body)?.radius,
                    reads.field(body, Body::COST)?,
                ))
            })
            .open()?;
    assert!(composed_report.from_checkpoint && flat_report.from_checkpoint);
    let drawing = Drawing {
        composed: composed.session(actor)?,
        flat: flat.session(actor)?,
        body,
        seat,
    };
    drawing.check(5, 15, 10, 5)?;
    let homes = Homes { composed, flat };
    assert_eq!(compare_backups(&homes, &dir.join("after"))?, layout);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    drawing.rebore(18)?;
    drawing.check(5, 18, 10, 8)?;
    assert_eq!(runs.load(Ordering::Relaxed), 2);
    Ok(())
}
