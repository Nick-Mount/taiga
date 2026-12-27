//! A version's pictures, which slowly go over into each other, and come closer or go away meanwhile.

/// How long each is there until the next starts over, and how much of that it fades in, in seconds.
const EACH: f32 = 9.0;
const FADES: f32 = 1.8;
/// How much bigger one is when it's closest.
pub const ZOOM: f32 = 1.08;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shown {
    pub index: usize,
    pub alpha: f32,
    pub zoom: f32,
}

impl Shown {
    pub fn still(index: usize) -> Self {
        Self { index, alpha: 1.0, zoom: 1.0 }
    }

    /// `since` it started to fade in.
    fn moving(index: usize, since: f32) -> Self {
        let part = since / (EACH + FADES);
        let closer = if index.is_multiple_of(2) { part } else { 1.0 - part };
        Self { index, alpha: (since / FADES).min(1.0), zoom: 1.0 + (ZOOM - 1.0) * closer }
    }
}

/// What's shown of so many pictures after so many seconds, from back to front: one, or two while the second fades in. A
/// single one stands still.
pub fn at(clock: f32, count: usize) -> Vec<Shown> {
    if count < 2 {
        return vec![Shown::still(0)];
    }
    let (turn, passed) = ((clock / EACH) as usize, clock % EACH);
    let mut shown = vec![Shown::moving(turn % count, passed + FADES)];
    let next = passed - (EACH - FADES);
    if next > 0.0 {
        shown.push(Shown::moving((turn + 1) % count, next));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_take_turns() {
        let index = |clock| at(clock, 3).iter().map(|shown| shown.index).collect::<Vec<_>>();
        assert_eq!(index(0.0), [0]);
        assert_eq!(index(EACH - 0.1), [0, 1]);
        assert_eq!(index(EACH + 0.1), [1]);
        assert_eq!(index(3.0 * EACH - 0.1), [2, 0]);
        assert_eq!(at(100.0, 1), [Shown::still(0)]);
    }

    #[test]
    fn nothing_jumps() {
        // Each picture, as it's seen: how much of it, and how close.
        let seen = |clock: f32| {
            let mut seen = [(0.0, 0.0); 3];
            let mut left = 1.0;
            for shown in at(clock, 3).iter().rev() {
                seen[shown.index] = (left * shown.alpha, shown.zoom);
                left *= 1.0 - shown.alpha;
            }
            seen
        };
        for step in 0..3000 {
            let (now, next) = (seen(step as f32 / 100.0), seen((step + 1) as f32 / 100.0));
            for (a, b) in now.iter().zip(next) {
                assert!((a.0 - b.0).abs() < 0.02, "{step}: {now:?} {next:?}");
                // How close it is only shows if it's there.
                assert!(a.0.min(b.0) < 0.02 || (a.1 - b.1).abs() < 0.001, "{step}: {now:?} {next:?}");
            }
        }
    }
}
