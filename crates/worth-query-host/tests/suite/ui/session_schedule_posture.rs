use worth_query_host::{SchedulePosture, Session};

fn change<P>(session: &Session<P>) {
    let _ = session.schedule_posture();
    let _ = session.set_schedule_posture(SchedulePosture::Running);
}

fn main() {}
