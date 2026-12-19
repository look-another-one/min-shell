//! Restarts a background job that fails or stops, so one error cannot silence a feature.

use std::{
    error::Error,
    panic::{AssertUnwindSafe, catch_unwind},
    thread,
    time::{Duration, Instant},
};

pub fn spawn<F>(name: &'static str, job: F)
where
    F: Fn() -> Result<(), Box<dyn Error>> + Send + 'static,
{
    thread::spawn(move || {
        let mut wait = 1;
        loop {
            let started = Instant::now();
            // a panic must restart the job too, not silently end its thread
            match catch_unwind(AssertUnwindSafe(&job)) {
                Ok(Ok(())) => eprintln!("{name}: stopped"),
                Ok(Err(e)) => eprintln!("{name}: {e}"),
                Err(_) => eprintln!("{name}: panicked"),
            }
            // a job that ran for a while was healthy: start the backoff over
            wait = if started.elapsed() > Duration::from_secs(30) {
                1
            } else {
                (wait * 2).min(60)
            };
            eprintln!("{name}: restarting in {wait}s");
            thread::sleep(Duration::from_secs(wait));
        }
    });
}
