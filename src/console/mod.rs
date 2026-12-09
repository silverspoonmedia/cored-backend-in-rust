mod inspire;

use laravel::schedule::Schedule;

#[laravel::schedule::tasks]
fn schedule(_schedule: &mut Schedule) {}
