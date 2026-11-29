//! A renderer made for a window on a thread of its own, so that the window
//! goes on answering the desktop while it starts. Making the pipelines the
//! first time on a GPU, or for a new version, takes the driver a while, and
//! a window whose events go unanswered for more than a few seconds is shown
//! as not responding. The splash is drawn from that thread meanwhile, at
//! the window's size as it changes.

use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};

use anyhow::{Result, anyhow};
use voxear_rhi::WindowHandles;

use crate::{Renderer, RendererSettings};

/// How many threads are making pipelines now (see [`exit_while_making`]).
static MAKING: AtomicUsize = AtomicUsize::new(0);

/// Waits until no thread is making pipelines: for tests, which end the
/// program once they are done.
#[cfg(test)]
pub(crate) fn wait_until_none_making() {
    while MAKING.load(Ordering::Acquire) > 0 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Counts a thread as making pipelines while it is held.
pub(crate) struct Making;

impl Making {
    pub fn begin() -> Self {
        MAKING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Making {
    fn drop(&mut self) {
        MAKING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Ends the program now when a thread is still making pipelines, as when
/// the endless Voxel Volumes' are still being made as a window closes;
/// otherwise does nothing. The driver's own clean-up, which the C library
/// runs as a program ends, crashes it under a thread still compiling, after
/// a minute's wait: so `ended`, the error the program ends with if any, is
/// logged, what was written flushed, and the program ends without it. Call
/// it once the windows are closed and the renderer dropped.
pub fn exit_while_making(ended: Option<&anyhow::Error>) {
    if MAKING.load(Ordering::Acquire) == 0 {
        return;
    }
    if let Some(error) = ended {
        tracing::error!("{error:#}");
    }
    tracing::debug!("ending while pipelines are being made");
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let code = i32::from(ended.is_some());
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    };
    #[cfg(not(unix))]
    std::process::exit(code);
}

/// What the window asks of a renderer while it starts.
#[derive(Default)]
pub(crate) struct Asked {
    size: Mutex<Option<(u32, u32)>>,
    stop: AtomicBool,
}

impl Asked {
    /// The window's size, when it has changed since this was last asked.
    pub fn new_size(&self) -> Option<(u32, u32)> {
        self.size.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }

    /// The window was closed: making the renderer stops.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// The window's handles, taken to the thread that makes the renderer. The
/// window stays where it was made, and outlives the renderer.
struct Handles(WindowHandles);

// SAFETY: the handles name the window to the driver, which may make a surface for it on any thread.
unsafe impl Send for Handles {}

impl Handles {
    fn window(self) -> WindowHandles {
        self.0
    }
}

/// A [`Renderer`] for a window, being made on a thread of its own. Ask for
/// it with [`take`](Self::take) as the window's events go on, and tell it
/// when the window resizes; dropped before it is made, it stops making the
/// pipelines and waits for those begun.
pub struct RendererStart {
    asked: Arc<Asked>,
    thread: Option<JoinHandle<Result<Renderer>>>,
    /// The window's size last told, for the renderer once it is made.
    size: Option<(u32, u32)>,
}

impl RendererStart {
    /// Begins making a renderer for the window, `width` by `height` now.
    ///
    /// # Safety
    /// The window must outlive this and the renderer.
    pub unsafe fn begin(window: WindowHandles, width: u32, height: u32, settings: &RendererSettings) -> Result<Self> {
        let asked = Arc::new(Asked::default());
        let (theirs, settings, handles) = (asked.clone(), settings.clone(), Handles(window));
        let thread = std::thread::Builder::new().name("renderer start".into()).spawn(move || {
            let _making = Making::begin();
            // Taken whole, not its field, which alone could not go to another thread.
            let window = handles.window();
            // SAFETY: the window outlives this, as `begin`'s caller promised.
            unsafe { Renderer::new_starting(window, (width, height), &settings, Some(&theirs)) }
        })?;
        Ok(Self { asked, thread: Some(thread), size: None })
    }

    /// The window is now `width` by `height`.
    pub fn resize(&mut self, width: u32, height: u32) {
        *self.asked.size.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((width, height));
        self.size = Some((width, height));
    }

    /// The renderer, once it is made, or why it could not be; `None` while
    /// it is still being made. Gives it once.
    pub fn take(&mut self) -> Option<Result<Renderer>> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        let made = self.thread.take()?.join().unwrap_or_else(|_| Err(anyhow!("making the renderer panicked")));
        Some(made.map(|mut renderer| {
            if let Some((width, height)) = self.size {
                renderer.resize(width, height);
            }
            renderer
        }))
    }

    /// Ends the program at once, as when its window is closed while the
    /// renderer starts: dropping a start waits for the pipelines being
    /// made, which may take the driver a minute.
    pub fn quit() -> ! {
        tracing::info!("closed while starting");
        exit_while_making(None);
        std::process::exit(0)
    }
}

impl Drop for RendererStart {
    fn drop(&mut self) {
        self.asked.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
