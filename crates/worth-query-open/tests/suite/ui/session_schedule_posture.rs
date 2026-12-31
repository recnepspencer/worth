use worth_query_host::Session;
use worth_query_ops::SchedulePosture;

fn change<P: worth_query_decl::lowering::ProgramScope>(session: &Session<P>) {
    let _ = session.schedule_posture();
    let _ = session.set_schedule_posture(SchedulePosture::Running);
}

fn main() {}
