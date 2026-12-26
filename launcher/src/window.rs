//! The launcher's window, or a picture of it.

use crate::app::App;
use crate::draw::{Canvas, LONGEST, Textures};
use egui::{Context, FullOutput, RawInput, ViewportId};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::window::{Icon, Window, WindowId};

pub const SIZE: [f32; 2] = [1080.0, 700.0];
const LEAST_SIZE: [f32; 2] = [760.0, 480.0];

type Surface = softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>;

struct Shown {
    window: Rc<Window>,
    surface: Surface,
    input: egui_winit::State,
}

struct Launcher {
    context: Context,
    app: App,
    textures: Textures,
    shown: Option<Shown>,
}

/// Something has to be drawn again.
struct Changed;

pub fn run(context: Context, app: App) -> Result<(), String> {
    let events = EventLoop::<Changed>::with_user_event().build().map_err(|error| error.to_string())?;
    let changed = events.create_proxy();
    context.set_request_repaint_callback(move |repaint| {
        // Later ones are asked for by what a frame returns.
        if repaint.delay.is_zero() {
            let _ = changed.send_event(Changed);
        }
    });
    let mut launcher = Launcher { context, app, textures: Textures::default(), shown: None };
    events.run_app(&mut launcher).map_err(|error| error.to_string())
}

impl Launcher {
    fn open(&self, events: &ActiveEventLoop) -> Result<Shown, String> {
        let icon = image::load_from_memory(include_bytes!("../icon.png")).expect("it's a picture").into_rgba8();
        let (width, height) = icon.dimensions();
        let look = Window::default_attributes()
            .with_title("Taiga Launcher")
            .with_window_icon(Icon::from_rgba(icon.into_raw(), width, height).ok())
            .with_inner_size(LogicalSize::new(SIZE[0], SIZE[1]))
            .with_min_inner_size(LogicalSize::new(LEAST_SIZE[0], LEAST_SIZE[1]));
        let window = Rc::new(events.create_window(look).map_err(|error| error.to_string())?);
        let screen = softbuffer::Context::new(events.owned_display_handle()).map_err(|error| error.to_string())?;
        let surface = Surface::new(&screen, window.clone()).map_err(|error| error.to_string())?;
        let scale = Some(window.scale_factor() as f32);
        let input = egui_winit::State::new(self.context.clone(), ViewportId::ROOT, &window, scale, None, Some(LONGEST));
        Ok(Shown { window, surface, input })
    }

    fn draw(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let Some(Shown { window, surface, input }) = &mut self.shown else { return Ok(()) };
        let size = window.inner_size();
        // It has none while it's minimized.
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        surface.resize(width, height).map_err(|error| error.to_string())?;
        let mut pixels = surface.buffer_mut().map_err(|error| error.to_string())?;
        let asked = input.take_egui_input(window);
        let canvas = Canvas { pixels: &mut pixels, width: size.width as usize, height: size.height as usize };
        let output = frame(&self.context, &mut self.app, &mut self.textures, asked, canvas);
        window.pre_present_notify();
        pixels.present().map_err(|error| error.to_string())?;
        let next = output.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |view| view.repaint_delay);
        input.handle_platform_output(window, output.platform_output);
        if next.is_zero() {
            window.request_redraw();
        } else {
            events.set_control_flow(Instant::now().checked_add(next).map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        }
        self.app.was_shown();
        if self.app.is_done() {
            events.exit();
        }
        Ok(())
    }
}

/// Without a window or somewhere to draw there's nothing to do.
fn or_quit<T>(done: Result<T, String>) -> T {
    done.unwrap_or_else(|error| {
        eprintln!("The window failed: {error}");
        std::process::exit(1)
    })
}

impl ApplicationHandler<Changed> for Launcher {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_none() {
            let shown = or_quit(self.open(events));
            shown.window.request_redraw();
            self.shown = Some(shown);
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(shown)) = (cause, &self.shown) {
            shown.window.request_redraw();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, _: Changed) {
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(Shown { window, input, .. }) = &mut self.shown else { return };
        match event {
            WindowEvent::RedrawRequested => or_quit(self.draw(events)),
            WindowEvent::CloseRequested => events.exit(),
            event => {
                if input.on_window_event(window, &event).repaint || matches!(event, WindowEvent::Resized(_)) {
                    window.request_redraw();
                }
            }
        }
    }
}

fn frame(context: &Context, app: &mut App, textures: &mut Textures, input: RawInput, mut canvas: Canvas) -> FullOutput {
    let mut output = context.run_ui(input, |ui| app.show(ui));
    let mut changes = std::mem::take(&mut output.textures_delta);
    textures.set(&changes);
    let scale = output.pixels_per_point;
    let shapes = context.tessellate(std::mem::take(&mut output.shapes), scale);
    canvas.pixels.fill(0);
    canvas.draw(&shapes, scale, textures);
    textures.free(&changes);
    // It wants to know that nothing was forgotten.
    changes.clear();
    output
}

/// Draw it without a window, once there's nothing left to wait for, after clicking at each of these places.
pub fn picture(context: &Context, app: &mut App, size: [f32; 2], scale: f32, clicks: &[egui::Pos2]) -> image::RgbImage {
    let (width, height) = ((size[0] * scale) as usize, (size[1] * scale) as usize);
    let mut pixels = vec![0; width * height];
    let mut textures = Textures::default();
    let started = Instant::now();
    let mut clicks = clicks.iter();
    let mut quiet = 0;
    let mut events = Vec::new();
    while !app.is_done() {
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            time: Some(started.elapsed().as_secs_f64()),
            events: std::mem::take(&mut events),
            max_texture_side: Some(LONGEST),
            ..RawInput::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        frame(context, app, &mut textures, input, Canvas { pixels: &mut pixels, width, height });
        app.was_shown();
        quiet = if app.is_waiting() { 0 } else { quiet + 1 };
        // What moves gets there.
        if quiet > 15 {
            let Some(&pos) = clicks.next() else { break };
            quiet = 0;
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            events = vec![egui::Event::PointerMoved(pos), press(true), press(false)];
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let bytes = pixels.iter().flat_map(|on| [(on >> 16) as u8, (on >> 8) as u8, *on as u8]).collect();
    image::RgbImage::from_raw(width as u32, height as u32, bytes).expect("it has that many pixels")
}
