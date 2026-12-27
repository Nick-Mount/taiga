//! Plays by itself in the game's own window, on a server, and tells how long everything in a frame took. It's what `bench`
//! can't tell without one: how it is with a screen, and with a world that's elsewhere. `tools/window-bench.py` sets that up.

use crate::bench::{report_gpu, spread};
use crate::gpu_times::PARTS;
use glam::Vec2;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use taiga_sim::Input;

/// How fast the player turns, in radians per second.
const TURN: f32 = 0.1;

pub struct Options {
    /// The server.
    pub address: String,
    /// The key of who plays there, if it isn't someone new.
    pub key: Option<PathBuf>,
    pub size: (u32, u32),
    pub fullscreen: bool,
    pub walks: bool,
    pub warm_up: f32,
    pub seconds: f32,
}

/// What a frame goes to, one after the other.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    /// Taking in what the server says, and taking steps.
    Client,
    /// Sound, and all that's small.
    Rest,
    /// Catching up with the world.
    Update,
    /// Until there's a picture to draw into. With vsync, this is where a frame waits for the screen.
    Acquire,
    /// Finding out what there is to see.
    Camera,
    /// Telling the graphics card what to draw.
    Draw,
    /// Handing the picture to the screen.
    Present,
}

const NAMES: [&str; 7] = ["client", "rest", "update", "acquire", "camera", "draw", "present"];

/// How long the parts of the frame that's being made took so far.
pub struct Laps {
    last: Instant,
    took: [Duration; NAMES.len()],
}

impl Laps {
    pub fn start() -> Self {
        Self { last: Instant::now(), took: Default::default() }
    }

    /// Say that what was done since the last time was this.
    pub fn done(&mut self, part: Part) {
        let now = Instant::now();
        self.took[part as usize] += now - self.last;
        self.last = now;
    }
}

struct Frame {
    took: [Duration; NAMES.len()],
    /// How long it was from the start of the frame before to that of this one.
    whole: Duration,
}

pub struct Trial {
    pub options: Options,
    /// When the player got there.
    since: Option<Instant>,
    last: Option<Instant>,
    frames: Vec<Frame>,
    gpu: Vec<[f32; PARTS.len()]>,
}

impl Trial {
    pub fn new(options: Options) -> Self {
        Self { options, since: None, last: None, frames: Vec::new(), gpu: Vec::new() }
    }

    pub fn input(&self) -> Input {
        let walk = if self.options.walks { Vec2::Y } else { Vec2::ZERO };
        Input { walk, jump: self.options.walks, run: self.options.walks, ..Default::default() }
    }

    /// How far to turn in so many seconds.
    pub fn turn(&self, passed: f32) -> f32 {
        if self.options.walks { passed * TURN } else { 0.0 }
    }

    /// Count a frame in the world, that began then.
    pub fn count(&mut self, began: Instant, laps: &Laps, gpu: Vec<[f32; PARTS.len()]>) {
        let since = *self.since.get_or_insert(began);
        let before = self.last.replace(began);
        if (began - since).as_secs_f32() < self.options.warm_up {
            return;
        }
        self.gpu.extend(gpu);
        if let Some(before) = before {
            self.frames.push(Frame { took: laps.took, whole: began - before });
        }
    }

    pub fn is_done(&self) -> bool {
        self.since.is_some_and(|since| since.elapsed().as_secs_f32() > self.options.warm_up + self.options.seconds)
    }

    pub fn report(&self) {
        let ms = |time: Duration| time.as_secs_f32() * 1000.0;
        let wholes: Vec<f32> = self.frames.iter().map(|f| ms(f.whole)).collect();
        if wholes.is_empty() {
            return println!("there were no frames");
        }
        println!(
            "{} frames, {:.1} per second",
            wholes.len(),
            1000.0 * wholes.len() as f32 / wholes.iter().sum::<f32>()
        );
        let rates: Vec<String> = each_second(&wholes).iter().map(ToString::to_string).collect();
        println!("in each second: {}", rates.join(" "));
        println!("{:>8} {:>7} {:>7} {:>7} {:>7}  ms", "", "median", "95%", "99%", "most");
        for (i, name) in NAMES.iter().enumerate() {
            println!("{name:>8} {}", spread(self.frames.iter().map(|f| ms(f.took[i])).collect()));
        }
        let waits = |f: &Frame| f.took[Part::Acquire as usize] + f.took[Part::Present as usize];
        let busy = |f: &Frame| ms(f.took.iter().sum::<Duration>() - waits(f));
        println!("{:>8} {}", "busy", spread(self.frames.iter().map(busy).collect()));
        println!("{:>8} {}", "whole", spread(wholes));
        let mut worst: Vec<_> = self.frames.iter().collect();
        worst.sort_by_key(|f| std::cmp::Reverse(f.whole));
        for f in worst.iter().take(8) {
            let parts = NAMES.iter().zip(f.took).map(|(name, took)| format!("{name} {:.1}", ms(took)));
            println!("{:.1} ms: {}", ms(f.whole), parts.collect::<Vec<_>>().join(", "));
        }
        report_gpu(&self.gpu);
    }
}

/// How many frames began in each whole second, by how many milliseconds each took.
fn each_second(wholes: &[f32]) -> Vec<usize> {
    let mut at = 0.0;
    let mut counts = Vec::new();
    for whole in wholes {
        at += whole;
        let second = (at / 1000.0) as usize;
        counts.resize(counts.len().max(second + 1), 0);
        counts[second] += 1;
    }
    // The last isn't over.
    counts.pop();
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_counted_by_the_second_they_are_in() {
        // Half a second at 20 per second, then a stall over the next whole one, then a bit more.
        let mut wholes = vec![50.0; 10];
        wholes.push(1600.0);
        wholes.extend([100.0; 10]);
        assert_eq!(each_second(&wholes), [10, 0, 9]);
    }
}
