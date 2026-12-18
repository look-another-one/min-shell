//! Freezes the screen: one grim capture per output, taken at the output's own scale.

use image::{ImageFormat, RgbaImage};
use std::{error::Error, process::Command, thread};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_output, wl_registry},
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub struct Capture {
    /// The output's name, such as `eDP-1`.
    pub output: String,
    pub image: RgbaImage,
}

pub fn all() -> Result<Vec<Capture>> {
    let names = output_names()?;
    let captures: Vec<Capture> = thread::scope(|s| {
        let jobs: Vec<_> = names
            .iter()
            .map(|name| s.spawn(move || grim(name)))
            .collect();
        names
            .iter()
            .zip(jobs)
            .filter_map(|(output, job)| match job.join() {
                Ok(Ok(image)) => Some(Capture {
                    output: output.clone(),
                    image,
                }),
                Ok(Err(e)) => {
                    eprintln!("screenshot: {output}: {e}");
                    None
                }
                Err(_) => None,
            })
            .collect()
    });
    if captures.is_empty() {
        return Err("no output could be captured".into());
    }
    Ok(captures)
}

fn grim(output: &str) -> Result<RgbaImage> {
    // ppm is uncompressed, so there is nothing to encode or decode slowly
    let out = Command::new(option_env!("GRIM").unwrap_or("grim"))
        .args(["-t", "ppm", "-o", output, "-"])
        .output()?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("grim: {}", why.trim()).into());
    }
    let image = image::load_from_memory_with_format(&out.stdout, ImageFormat::Pnm)?;
    Ok(image.into_rgba8())
}

#[derive(Default)]
struct Outputs(Vec<String>);

impl Dispatch<wl_registry::WlRegistry, ()> for Outputs {
    fn event(
        _: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
            && interface == "wl_output"
        {
            // the name event came with version 4
            let _: wl_output::WlOutput = registry.bind(name, version.min(4), qh, ());
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for Outputs {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            state.0.push(name);
        }
    }
}

/// Names of all outputs, straight from the compositor.
fn output_names() -> Result<Vec<String>> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    conn.display().get_registry(&queue.handle(), ());
    let mut outputs = Outputs::default();
    // the first round trip lists the globals and binds the outputs, the second gets their names
    for _ in 0..2 {
        queue.roundtrip(&mut outputs).map_err(|e| e.to_string())?;
    }
    Ok(outputs.0)
}
