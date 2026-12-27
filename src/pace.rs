//! When to begin each frame, where the screen can't be left to say.
//!
//! On Wayland, a frame that waits for the screen only begins once the one before it is shown. So the processor and the
//! graphics card take turns, rather than work on two frames at once, and as soon as both together take longer than the screen
//! shows a picture for, every frame is a whole picture late: 30 per second, though each of them could do 60 with ease. There,
//! the game goes by the clock instead, and the screen shows the newest picture that's done.

use std::time::{Duration, Instant};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Window;

/// How many pictures a screen shows in 1000 seconds, if it doesn't tell.
const USUAL_RATE: u32 = 60_000;

pub struct Pace {
    /// When the next frame begins.
    due: Instant,
}

impl Pace {
    /// `None` if the screen says when, as `modes` is what it can do with pictures.
    pub fn of(window: &Window, modes: &[wgpu::PresentMode]) -> Option<Self> {
        let is_wayland = window.display_handle().is_ok_and(|on| matches!(on.as_raw(), RawDisplayHandle::Wayland(_)));
        let has_newest = modes.contains(&wgpu::PresentMode::Mailbox);
        (is_wayland && has_newest).then(|| Self { due: Instant::now() })
    }

    /// Wait until it's time for the next frame, on the screen that the window is on.
    pub fn wait(&mut self, window: &Window) {
        let rate = window.current_monitor().and_then(|monitor| monitor.refresh_rate_millihertz());
        let now = Instant::now();
        self.due = next(self.due, now, how_long(rate));
        std::thread::sleep(self.due.saturating_duration_since(now));
    }
}

/// How long a screen shows a picture for.
fn how_long(rate: Option<u32>) -> Duration {
    Duration::from_secs(1000) / rate.filter(|&rate| rate > 0).unwrap_or(USUAL_RATE)
}

/// When the frame after the one that was due then begins. One that took a bit too long doesn't put off those after it, but
/// after a long stall, there's no catching up.
fn next(due: Instant, now: Instant, frame: Duration) -> Instant {
    let next = due + frame;
    if now > next + frame { now } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_the_rhythm_of_the_screen() {
        let ms = Duration::from_millis;
        let (due, frame) = (Instant::now(), ms(10));
        // In time, a bit late, and after a stall.
        assert_eq!(next(due, due + ms(4), frame), due + ms(10));
        assert_eq!(next(due, due + ms(15), frame), due + ms(10));
        assert_eq!(next(due, due + ms(300), frame), due + ms(300));
    }

    #[test]
    fn a_frame_is_as_long_as_the_screen_says() {
        assert_eq!(how_long(Some(125_000)), Duration::from_millis(8));
        // Some don't say, or that it's 0.
        assert_eq!(how_long(None), how_long(Some(60_000)));
        assert_eq!(how_long(Some(0)), how_long(Some(60_000)));
    }
}
