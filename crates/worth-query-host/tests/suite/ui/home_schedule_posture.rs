use worth_query_host::{Error, Home, Receipt, SchedulePosture};

fn change<P>(home: &Home<P>) -> Result<Receipt, Error> {
    let _: SchedulePosture = home.schedule_posture()?;
    home.set_schedule_posture(SchedulePosture::Running)
}

fn main() {}
