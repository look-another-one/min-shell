//! Restarts a background job that fails or stops, so one error cannot silence a feature.

use std::{
    error::Error,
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
            match job() {
                Ok(()) => eprintln!("{name}: stopped"),
                Err(e) => eprintln!("{name}: {e}"),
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
