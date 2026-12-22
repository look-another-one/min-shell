//! Freezes the screen. Each output is copied by the compositor straight into shared memory
//! (wlr-screencopy): no child process, no image encoding, and the bytes are already BGRA,
//! the order GPUI draws. Rotated outputs and unusual pixel formats fall back to grim.

use image::{ImageFormat, RgbaImage};
use std::{
    error::Error,
    fs::File,
    io,
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::fs::FileExt,
    },
    process::Command,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// A compositor that never answers must not freeze the daemon.
const TIMEOUT: Duration = Duration::from_secs(1);

pub struct Capture {
    /// The output's name, such as `eDP-1`.
    pub output: String,
    /// The pixels in BGRA order, despite the type's name.
    pub bgra: RgbaImage,
}

struct Output {
    proxy: wl_output::WlOutput,
    name: String,
    rotated: bool,
}

/// One output's frame while the compositor works on it.
#[derive(Default)]
struct Shot {
    /// The offered shm buffer: format, width, height, stride.
    offer: Option<(wl_shm::Format, u32, u32, u32)>,
    file: Option<File>,
    buffer: Option<wl_buffer::WlBuffer>,
    y_invert: bool,
    /// Some(true) once the pixels are in the file, Some(false) if this shot failed.
    done: Option<bool>,
}

#[derive(Default)]
struct State {
    outputs: Vec<Output>,
    shm: Option<wl_shm::WlShm>,
    manager: Option<ZwlrScreencopyManagerV1>,
    shots: Vec<Shot>,
}

pub fn all() -> Result<Vec<Capture>> {
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue::<State>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    // the first round trip lists the globals, the second gets the outputs' names
    for _ in 0..2 {
        queue.roundtrip(&mut state)?;
    }

    // ask for every output at once, so they are copied side by side
    if let (Some(manager), Some(_)) = (&state.manager, &state.shm) {
        for (i, output) in state.outputs.iter().enumerate() {
            let mut shot = Shot::default();
            if output.rotated {
                shot.done = Some(false);
            } else {
                manager.capture_output(0, &output.proxy, &qh, i);
            }
            state.shots.push(shot);
        }
        if let Err(e) = wait(&mut queue, &mut state) {
            eprintln!("screenshot: screencopy: {e}");
        }
    }

    let mut captures = Vec::new();
    for (i, output) in state.outputs.iter().enumerate() {
        let native = state.shots.get(i).and_then(read);
        match native.map_or_else(|| grim(&output.name), Ok) {
            Ok(bgra) => captures.push(Capture {
                output: output.name.clone(),
                bgra,
            }),
            Err(e) => eprintln!("screenshot: {}: {e}", output.name),
        }
    }
    if captures.is_empty() {
        return Err("no output could be captured".into());
    }
    Ok(captures)
}

/// Dispatches events until every shot is finished or the time is up.
fn wait(queue: &mut EventQueue<State>, state: &mut State) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        queue.dispatch_pending(state)?;
        if state.shots.iter().all(|s| s.done.is_some()) {
            return Ok(());
        }
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let mut fd = libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `fd` is one valid pollfd and outlives the call
        if unsafe { libc::poll(&mut fd, 1, left.as_millis() as libc::c_int) } <= 0 {
            return Err("timed out".into());
        }
        guard.read()?;
    }
}

/// Turns a finished shot into an image; None means "use grim instead".
fn read(shot: &Shot) -> Option<RgbaImage> {
    use wl_shm::Format::{Abgr8888, Argb8888, Xbgr8888, Xrgb8888};

    if shot.done != Some(true) {
        return None;
    }
    let (format, width, height, stride) = shot.offer?;
    let row = width as usize * 4;
    let mut data = vec![0; stride as usize * height as usize];
    shot.file.as_ref()?.read_exact_at(&mut data, 0).ok()?;

    // drop the padding at the end of each row, in place
    if stride as usize != row {
        for y in 1..height as usize {
            let from = y * stride as usize;
            data.copy_within(from..from + row, y * row);
        }
        data.truncate(row * height as usize);
    }
    if matches!(format, Xbgr8888 | Abgr8888) {
        data.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    }
    // the X in XRGB is garbage; a screen is opaque anyway
    if matches!(format, Xrgb8888 | Xbgr8888 | Argb8888 | Abgr8888) {
        data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    let mut image = RgbaImage::from_raw(width, height, data)?;
    if shot.y_invert {
        image::imageops::flip_vertical_in_place(&mut image);
    }
    Some(image)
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
    let mut image =
        image::load_from_memory_with_format(&out.stdout, ImageFormat::Pnm)?.into_rgba8();
    image.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Ok(image)
}

/// An anonymous file in memory that the compositor can write into.
fn memfd(size: u64) -> io::Result<File> {
    // SAFETY: the name is a valid C string
    let fd = unsafe { libc::memfd_create(c"min-shell-shot".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is new and nothing else owns it
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(size)?;
    Ok(file)
}

impl State {
    /// Gives the compositor a buffer of the size it offered and asks it to fill it.
    fn copy(&mut self, i: usize, proxy: &ZwlrScreencopyFrameV1, qh: &QueueHandle<Self>) {
        let (Some(shm), Some(shot)) = (&self.shm, self.shots.get_mut(i)) else {
            return;
        };
        let Some((format, width, height, stride)) = shot.offer else {
            shot.done = Some(false);
            return;
        };
        let size = u64::from(stride) * u64::from(height);
        let (Ok(file), Ok(len)) = (memfd(size), i32::try_from(size)) else {
            shot.done = Some(false);
            return;
        };
        let pool = shm.create_pool(file.as_fd(), len, qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            stride as i32,
            format,
            qh,
            (),
        );
        pool.destroy();
        proxy.copy(&buffer);
        shot.file = Some(file);
        shot.buffer = Some(buffer);
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, usize> for State {
    fn event(
        state: &mut Self,
        proxy: &ZwlrScreencopyFrameV1,
        event: frame::Event,
        &i: &usize,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use wl_shm::Format::{Abgr8888, Argb8888, Xbgr8888, Xrgb8888};

        match event {
            frame::Event::Buffer {
                format: WEnum::Value(format @ (Argb8888 | Xrgb8888 | Abgr8888 | Xbgr8888)),
                width,
                height,
                stride,
            } => {
                if let Some(shot) = state.shots.get_mut(i) {
                    shot.offer = Some((format, width, height, stride));
                }
                // before version 3 there is no BufferDone
                if Proxy::version(proxy) < 3 {
                    state.copy(i, proxy, qh);
                }
            }
            frame::Event::BufferDone => state.copy(i, proxy, qh),
            frame::Event::Flags {
                flags: WEnum::Value(flags),
            } => {
                if let Some(shot) = state.shots.get_mut(i) {
                    shot.y_invert = flags.contains(frame::Flags::YInvert);
                }
            }
            frame::Event::Ready { .. } | frame::Event::Failed => {
                if let Some(shot) = state.shots.get_mut(i) {
                    shot.done = Some(matches!(event, frame::Event::Ready { .. }));
                    if let Some(buffer) = shot.buffer.take() {
                        buffer.destroy();
                    }
                }
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_output" => {
                let i = state.outputs.len();
                // the name event came with version 4
                let proxy = registry.bind(name, version.min(4), qh, i);
                state.outputs.push(Output {
                    proxy,
                    name: String::new(),
                    rotated: false,
                });
            }
            "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
            "zwlr_screencopy_manager_v1" => {
                state.manager = Some(registry.bind(name, version.min(3), qh, ()));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        &i: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state.outputs.get_mut(i) else {
            return;
        };
        match event {
            wl_output::Event::Name { name } => output.name = name,
            wl_output::Event::Geometry { transform, .. } => {
                output.rotated = !matches!(transform, WEnum::Value(wl_output::Transform::Normal));
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ZwlrScreencopyManagerV1);
