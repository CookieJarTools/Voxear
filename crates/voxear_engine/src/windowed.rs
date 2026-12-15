use std::{path::PathBuf, sync::Arc, time::Instant};

use anyhow::{Context, Result};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use voxear_render::{
    DEBUG_VIEW_AMBIENT_OCCLUSION, DEBUG_VIEW_CASCADES, DEBUG_VIEW_LIGHT_COMPLEXITY, DEBUG_VIEW_LOD,
    DEBUG_VIEW_MESHLETS, DEBUG_VIEW_NONE, DEBUG_VIEW_NORMALS, Renderer, RendererSettings, RendererStart, ViewOptions,
};
use voxear_rhi::{RenderDoc, WindowHandles};
use voxear_scripting::CursorLock;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{CursorGrabMode, Fullscreen, Window, WindowId},
};

use voxear_ui::Key as UiKey;

use crate::{
    Engine, dev_console::ConsoleAction, fly_camera::FlyCamera, game::Game, game_link::GameLink,
    remote_console::RemoteConsole, stats_overlay::StatsOverlay,
};

/// Called once the renderer exists, typically to load the start level.
pub type Setup = Box<dyn FnOnce(&mut Game, &mut Renderer) -> Result<()>>;

/// How a game's window opens, and what it offers beside the game.
pub struct WindowOptions {
    pub title: String,
    /// Its size in logical pixels, when windowed.
    pub size: (u32, u32),
    /// Fill the screen, borderless, rather than open a window.
    pub fullscreen: bool,
    /// Stop after this many frames.
    pub frames: Option<u64>,
    /// Start with the stats overlay shown.
    pub stats: bool,
    /// The stats overlay on F1 without the other tools, as a build's
    /// profile can ask for its players.
    pub stats_key: bool,
    /// The fly camera, the stats overlay on F1, the debug views and RenderDoc
    /// captures: for working on a game, not for playing it.
    pub tools: bool,
    /// Where `vox console` finds the game, with its tools: the folder the
    /// console's address is kept in (see [`remote_console`]), and the link
    /// tools watch the game through (see [`game_link`]).
    ///
    /// [`remote_console`]: crate::remote_console
    /// [`game_link`]: crate::game_link
    pub console: Option<PathBuf>,
}

impl WindowOptions {
    /// A window for working on a game, with every tool, as `vox run` opens.
    pub fn tools(title: &str) -> Self {
        Self {
            title: title.to_string(),
            size: (1280, 720),
            fullscreen: false,
            frames: None,
            stats: false,
            stats_key: true,
            tools: true,
            console: None,
        }
    }
}

/// Runs the engine in a window until it is closed, or for `options.frames`
/// frames.
pub fn run_windowed(game: Game, options: WindowOptions, settings: RendererSettings, setup: Setup) -> Result<()> {
    let event_loop = event_loop(settings.renderdoc || RenderDoc::is_loaded()).context("creating the event loop")?;
    let remote = options.console.as_deref().filter(|_| options.tools).and_then(|folder| {
        RemoteConsole::listen(folder)
            .inspect_err(|error| tracing::warn!("vox console cannot reach this game: {error:#}"))
            .ok()
    });
    let link = options.console.as_deref().filter(|_| options.tools).and_then(|folder| {
        GameLink::listen(folder)
            .inspect_err(|error| tracing::warn!("tools cannot watch this game: {error:#}"))
            .ok()
    });
    let free = options.tools && frees_camera(&game.engine);
    let mut app = App {
        remote,
        link,
        game,
        settings,
        debug_view: DEBUG_VIEW_NONE,
        fly: FlyCamera::default(),
        free,
        overlay: StatsOverlay::new(options.stats),
        options,
        setup: Some(setup),
        starting: None,
        renderer: None,
        window: None,
        last: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    let ended = app.error.take();
    // The window and renderer closed first: what ends the program at once needs them gone.
    drop(app);
    voxear_render::exit_while_making(ended.as_ref());
    ended.map_or(Ok(()), Err)
}

/// Whether the right mouse button flies the tools' camera from the start:
/// where no scripts run, so nothing else reads the mouse; with scripts it is
/// the game's, as a shooter aims with it, until F8.
fn frees_camera(engine: &Engine) -> bool {
    engine.scripts().is_none()
}

/// RenderDoc cannot capture Wayland windows (its layer hides
/// `VK_KHR_wayland_surface`), so with RenderDoc in the process the window
/// opens through X11 instead, which XWayland provides on Wayland desktops.
fn event_loop(renderdoc: bool) -> Result<EventLoop<()>, winit::error::EventLoopError> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if renderdoc && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        tracing::info!("RenderDoc cannot capture Wayland windows, so this run uses X11 (XWayland)");
        return EventLoop::builder().with_x11().build();
    }
    let _ = renderdoc;
    EventLoop::new()
}

struct App {
    /// Lines `vox console` sends, while the game has its tools.
    remote: Option<RemoteConsole>,
    /// Calls from tools watching the game, while it has its tools.
    link: Option<GameLink>,
    game: Game,
    settings: RendererSettings,
    debug_view: u32,
    fly: FlyCamera,
    /// Whether the right mouse button flies the tools' camera, rather than
    /// being the game's (see `frees_camera`); F8 switches it.
    free: bool,
    options: WindowOptions,
    setup: Option<Setup>,
    // Declared before the window so they are dropped first: the surface borrows the window.
    /// The renderer being made on a thread of its own, while the window goes
    /// on answering the desktop (see `RendererStart`).
    starting: Option<RendererStart>,
    renderer: Option<Renderer>,
    window: Option<Arc<Window>>,
    last: Option<Instant>,
    overlay: StatsOverlay,
    error: Option<anyhow::Error>,
}

impl App {
    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (width, height) = self.options.size;
        let attributes = Window::default_attributes()
            .with_title(&self.options.title)
            .with_inner_size(LogicalSize::new(width as f64, height as f64))
            .with_fullscreen(self.options.fullscreen.then_some(Fullscreen::Borderless(None)));
        let window = Arc::new(event_loop.create_window(attributes)?);
        let size = window.inner_size();
        let handles =
            WindowHandles { display: window.display_handle()?.as_raw(), window: window.window_handle()?.as_raw() };
        // The project's `[graphics]`: vsync and the GPU's features, unless the environment says otherwise.
        let graphics = self.game.project.file.graphics;
        graphics.put();
        self.starting = Some(unsafe { RendererStart::begin(handles, size.width, size.height, &self.settings)? });
        self.window = Some(window);
        Ok(())
    }

    /// Loads the game once the renderer is made. Until then the window is
    /// looked at again a few times a second, answering the desktop.
    fn finish_starting(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let Some(start) = self.starting.as_mut() else { return Ok(()) };
        let Some(made) = start.take() else {
            let soon = Instant::now() + std::time::Duration::from_millis(30);
            event_loop.set_control_flow(ControlFlow::WaitUntil(soon));
            return Ok(());
        };
        self.starting = None;
        event_loop.set_control_flow(ControlFlow::Wait);
        let mut renderer = made?;
        let graphics = self.game.project.file.graphics;
        // HDR output to start with before a game's options set it: the project's, or to try a display with,
        // `VOXEAR_HDR=on`, `hdr10` or `scrgb`.
        let asked = std::env::var("VOXEAR_HDR").ok().and_then(|asked| hdr_choice(&asked));
        let project = (graphics.hdr != crate::project::HdrName::Off).then(|| graphics.hdr.into());
        if let Some(hdr) = asked.or(project) {
            self.game.display.hdr.hdr = hdr;
            self.game.display.hdr_changed = true;
        }
        if let Some(setup) = self.setup.take() {
            renderer.show_splash("Loading");
            setup(&mut self.game, &mut renderer)?;
        }
        self.renderer = Some(renderer);
        if self.options.tools {
            self.say_camera();
            tracing::info!("F1 shows frame stats, and the key left of 1 opens the console");
        }
        Ok(())
    }

    /// Says what the right mouse button does: flies the tools' camera, or is
    /// the game's until F8 frees the camera.
    fn say_camera(&self) {
        if self.free {
            tracing::info!(
                "hold the right mouse button to fly: WASD to move, Q/E down/up, Shift faster, wheel for speed; \
                 F8 gives the mouse back to the game"
            );
        } else {
            tracing::info!("the mouse is the game's: F8 frees the camera, to fly it with the right mouse button");
        }
    }

    /// Frees the tools' camera, or gives the mouse back to the game.
    fn toggle_free(&mut self) {
        self.free = !self.free;
        if !self.free {
            self.set_flying(false);
        }
        self.say_camera();
    }

    /// Captures the mouse while flying so it can turn without limit. The game
    /// hears nothing while it flies, so starting lets go of all it holds, as
    /// the right button just pressed: otherwise it would never hear them let
    /// go, and an aim on that button would stay held.
    fn set_flying(&mut self, flying: bool) {
        if flying == self.fly.is_looking() {
            return;
        }
        self.fly.set_looking(flying);
        if flying {
            self.game.input.release_all();
        }
        let Some(window) = &self.window else { return };
        if flying {
            if window.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                let _ = window.set_cursor_grab(CursorGrabMode::Confined);
            }
            window.set_cursor_visible(false);
        } else {
            // Back to the mouse as the game's scripts want it.
            self.game.display.cursor_changed = true;
        }
    }

    /// Tells the scripts the window's size, before a frame.
    fn measure_window(&mut self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        let display = &mut self.game.display;
        (display.width, display.height) = (size.width, size.height);
        display.fullscreen = window.fullscreen().is_some();
        if let Some(renderer) = &self.renderer {
            display.hdr_shown = renderer.display().1;
        }
    }

    /// Makes what the scripts asked of the window and the mouse, after a
    /// frame: a size and full screen, and the mouse shown or hidden and held.
    /// The mouse is left alone while it flies the camera.
    fn apply_display(&mut self) {
        let Some(window) = &self.window else { return };
        let display = &mut self.game.display;
        if std::mem::take(&mut display.hdr_changed)
            && let Some(renderer) = &mut self.renderer
            && let Err(error) = renderer.set_display(display.hdr)
        {
            tracing::error!("could not change the display's HDR output: {error:#}");
        }
        if let Some((width, height, fullscreen)) = display.asked.take() {
            window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
            if !fullscreen {
                let _ = window.request_inner_size(PhysicalSize::new(width, height));
            }
        }
        if !display.cursor_changed || self.fly.is_looking() {
            return;
        }
        display.cursor_changed = false;
        let grab = match display.cursor_lock {
            CursorLock::None => CursorGrabMode::None,
            CursorLock::Locked => CursorGrabMode::Locked,
            CursorLock::Confined => CursorGrabMode::Confined,
        };
        // Some systems lock only by confining, and some confine only by locking.
        if window.set_cursor_grab(grab).is_err() {
            let other = if grab == CursorGrabMode::Locked { CursorGrabMode::Confined } else { CursorGrabMode::Locked };
            let _ = window.set_cursor_grab(other);
        }
        window.set_cursor_visible(display.cursor_visible && display.cursor_lock != CursorLock::Locked);
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let now = Instant::now();
        let delta = self.last.map_or(0.0, |last| (now - last).as_secs_f32());
        self.last = Some(now);
        // Lines logged in this frame say so, numbered as the frames tools read.
        voxear_core::logging::set_frame(self.game.engine.time().frame);
        if let Some(link) = &mut self.link {
            link.begin_frame();
        }
        self.fly.update(&mut self.game.engine.world, delta);
        self.measure_window();
        self.game.tick(delta, self.renderer.as_mut());
        self.apply_display();
        if self.options.tools && self.overlay.update_console(Some(&mut self.game.engine)) == Some(ConsoleAction::Quit) {
            event_loop.exit();
        }
        if let Some(remote) = &self.remote {
            let (overlay, engine) = (&mut self.overlay, &mut self.game.engine);
            let mut quit = false;
            remote.poll(|line| {
                let (said, action) = overlay.run_remote(line, engine);
                quit |= action == Some(ConsoleAction::Quit);
                said
            });
            if quit {
                event_loop.exit();
            }
        }
        if let (Some(renderer), Some(window)) = (self.renderer.as_mut(), &self.window) {
            let network = self.game.engine.world.resource::<crate::net::NetSession>().map(|s| s.stats());
            self.overlay.show_network(network);
            self.overlay.update(delta, renderer);
            let size = window.inner_size();
            let scale = window.scale_factor() as f32;
            // UI Panels in the world, pointed at from the camera, unless the tools' camera flies.
            let pointer = (!self.fly.is_looking()).then(|| self.game.input.devices().mouse().position);
            let view = [0.0, 0.0, size.width as f32, size.height as f32];
            self.game.show_panels(renderer, (view, None), pointer, delta)?;
            // The game's own UI over the whole window, under the tools.
            self.game.ui.draw(renderer, delta, [0, 0, size.width, size.height], scale)?;
            self.overlay.show_debug_texts(&self.game.engine.world, (size.width, size.height), scale);
            self.overlay.draw(renderer, (size.width, size.height), scale)?;
            let base = ViewOptions { debug_view: self.debug_view, ..ViewOptions::default() };
            crate::camera_rigs::set_view_aspect(&mut self.game.engine.world, size.width as f32, size.height as f32);
            crate::cameras::look_through(&mut self.game.engine.world, renderer, base)?;
            renderer.render(&self.game.engine.world, self.game.engine.time().elapsed as f32)?;
        }
        if let Some(link) = &mut self.link {
            let (overlay, engine) = (&mut self.overlay, &mut self.game.engine);
            let mut quit = false;
            link.end_frame(engine.time().frame, delta * 1000.0, self.renderer.as_mut(), |line| {
                let (said, action) = overlay.run_remote(line, engine);
                quit |= action == Some(ConsoleAction::Quit);
                said
            });
            if quit {
                event_loop.exit();
            }
        }
        if self.options.frames.is_some_and(|limit| self.game.engine.time().frame >= limit) {
            event_loop.exit();
        }
        Ok(())
    }

    /// Development keys until the editor exists: F1 shows frame stats; F12
    /// captures a frame in RenderDoc; F2 to F7 toggle the LOD, shadow
    /// cascade, light complexity, normals, meshlets and ambient occlusion
    /// views; F8 frees the camera or gives the mouse back to the game.
    fn key(&mut self, key: &Key) {
        // A build's players can have the stats on F1 with none of the other tools.
        if !self.options.tools && self.options.stats_key && *key == Key::Named(NamedKey::F1) {
            return self.overlay.toggle();
        }
        if self.options.tools && *key == Key::Named(NamedKey::F8) {
            return self.toggle_free();
        }
        let Some(renderer) = self.renderer.as_mut().filter(|_| self.options.tools) else { return };
        let view = match key {
            Key::Named(NamedKey::F1) => return self.overlay.toggle(),
            Key::Named(NamedKey::F12) => return renderer.capture_next_frame(),
            Key::Named(NamedKey::F2) => DEBUG_VIEW_LOD,
            Key::Named(NamedKey::F3) => DEBUG_VIEW_CASCADES,
            Key::Named(NamedKey::F4) => DEBUG_VIEW_LIGHT_COMPLEXITY,
            Key::Named(NamedKey::F5) => DEBUG_VIEW_NORMALS,
            Key::Named(NamedKey::F6) => DEBUG_VIEW_MESHLETS,
            Key::Named(NamedKey::F7) => DEBUG_VIEW_AMBIENT_OCCLUSION,
            _ => return,
        };
        self.debug_view = if self.debug_view == view { DEBUG_VIEW_NONE } else { view };
        renderer.set_view_options(ViewOptions { debug_view: self.debug_view, ..ViewOptions::default() });
    }

    /// The console's keys, before its text field sees them: the key left of 1
    /// opens and closes it, and while open, Up, Down, Tab and Escape are its.
    fn console_key(&mut self, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else { return false };
        if event.state != ElementState::Pressed {
            return false;
        }
        if event.physical_key == PhysicalKey::Code(KeyCode::Backquote) {
            if !event.repeat {
                self.set_flying(false);
                self.overlay.toggle_console();
            }
            return true;
        }
        let key = match &event.logical_key {
            Key::Named(NamedKey::ArrowUp) => UiKey::Up,
            Key::Named(NamedKey::ArrowDown) => UiKey::Down,
            Key::Named(NamedKey::Tab) => UiKey::Tab,
            Key::Named(NamedKey::Escape) => UiKey::Escape,
            _ => return false,
        };
        self.overlay.console_key(key, Some(&self.game.engine))
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: anyhow::Error) {
        self.error = Some(error);
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(error) = self.create_window(event_loop)
        {
            self.fail(event_loop, error);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // The overlay sees input first; what it uses, the game does not. While
        // flying the cursor is captured and points at nothing, so the pointer is left out.
        let pointer = matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. });
        if self.options.tools && self.console_key(&event) {
            return;
        }
        if self.options.tools && !(pointer && self.fly.is_looking()) && self.overlay.handle(&event) {
            return;
        }
        // Then the game's own UI, which takes what is over it.
        if !self.fly.is_looking() && !self.game.ui.is_empty() && crate::ui_input::handle(self.game.ui.ui(), &event) {
            return;
        }
        // Then the UI Panels in the world, which take a click that lands on one.
        if !self.fly.is_looking() && self.game.ui.panel_input(&event) {
            return;
        }
        // Then the game's input, unless the tools' camera is flying.
        if !self.fly.is_looking() {
            self.game.input.handle(&event);
        }
        match event {
            // Nothing is loaded yet to save or close, and the pipelines being made would be waited for.
            WindowEvent::CloseRequested if self.starting.is_some() => RendererStart::quit(),
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.resize(size.width, size.height);
                }
                if let Some(start) = self.starting.as_mut() {
                    start.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key
                    && self.options.tools
                {
                    self.fly.key(code, pressed);
                }
                if pressed && !event.repeat {
                    self.key(&event.logical_key);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } if self.options.tools && self.free => {
                self.set_flying(state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } if self.options.tools && self.free => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => position.y as f32 / 40.0,
                };
                self.fly.scroll(notches);
            }
            WindowEvent::Focused(false) => self.set_flying(false),
            // The game waits for the renderer, and its scenes, before its first frame.
            WindowEvent::RedrawRequested if self.starting.is_some() => {}
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.frame(event_loop) {
                    // Out of the GPU's memory, the next thing is cut and the game goes on without it.
                    match self.renderer.as_mut().map(|renderer| renderer.fit_after(&error)) {
                        Some(Ok(true)) => {}
                        Some(Err(none_left)) => self.fail(event_loop, error.context(none_left.to_string())),
                        _ => self.fail(event_loop, error),
                    }
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && !self.fly.is_looking()
        {
            self.game.input.mouse_moved(delta.0, delta.1);
        }
        if let DeviceEvent::MouseMotion { delta } = event
            && self.options.tools
        {
            self.fly.look(delta.0, delta.1);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.starting.is_some() {
            if let Err(error) = self.finish_starting(event_loop) {
                self.fail(event_loop, error);
            }
            if self.starting.is_some() {
                return;
            }
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.starting = None;
        self.renderer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_scripts_running_the_right_mouse_button_flies_at_once() {
        assert!(frees_camera(&Engine::new()), "nothing else reads the mouse");
    }
}

/// HDR output as `VOXEAR_HDR` names it.
fn hdr_choice(name: &str) -> Option<voxear_render::display::HdrChoice> {
    use voxear_render::display::HdrChoice;
    match name.to_ascii_lowercase().as_str() {
        "on" | "1" => Some(HdrChoice::On),
        "hdr10" => Some(HdrChoice::Hdr10),
        "scrgb" => Some(HdrChoice::ScRgb),
        "off" | "0" => Some(HdrChoice::Off),
        _ => None,
    }
}
