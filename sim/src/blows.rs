//! How players hit, throw and shoot. A player's own computer moves their arm and says what they do with it, or it would all
//! come late, and miss. The server does the same as soon as it hears of it, to what they saw then: see `hindsight`.

use crate::damage::Victim;
use crate::hands::HIT_INTERVAL;
use crate::item::Item;
use crate::players::Motion;
use crate::{Input, Sim, TICK, hindsight};
use serde::{Deserialize, Serialize};

/// Seconds that the button is held to throw a spear or shoot rather than stab or hit, and after which the arm is raised.
const AIM: f32 = 0.3;
const RAISE: f32 = 0.1;
/// Seconds until a bow is drawn all the way.
const DRAW: f32 = 1.0;
/// Seconds that a swing of the arm takes: one to each sound of digging.
pub(crate) const SWING: f32 = crate::hands::DIG_SOUND;
/// How many seconds too early a client can say that its player hits again, as what it says comes unevenly.
const EARLY: f32 = 0.35;

/// The arm that hits, throws and shoots. A client has its own player's right away, and only hears of those of others.
#[derive(Default, Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) struct Arm {
    /// Whether the button was down.
    pub dig_held: bool,
    /// Seconds that a spear has been held ready to throw, or a bow has been drawn, if it is.
    aim: Option<f32>,
    /// Which of those it is.
    aims_with: Option<Item>,
    pub until_next_hit: f32,
    /// Seconds since it began to swing, if it's swinging.
    swing: Option<f32>,
    /// Whether the other arm swings along, to hit with a knife in each hand.
    both_swing: bool,
    /// How many seconds later than everything else it's to be drawn, as steps don't come at the same time as the news.
    #[serde(skip)]
    pub later: f32,
}

impl Arm {
    /// How long something took until it's drawn, `t` (0 to 1) of the way from the last tick to this one.
    fn drawn(&self, time: f32, t: f32) -> f32 {
        time - TICK * (1.0 - t) + self.later
    }

    pub fn swing(&self, t: f32) -> Option<f32> {
        self.swing.map(|time| (self.drawn(time, t) / SWING).clamp(0.0, 1.0))
    }

    pub fn both_swing(&self) -> bool {
        self.both_swing
    }

    fn raised(&self, t: f32, until: f32) -> f32 {
        self.aim.map_or(0.0, |time| ((self.drawn(time, t) - RAISE) / (until - RAISE)).clamp(0.0, 1.0))
    }

    /// How far it's raised to throw, 0 to 1.
    pub fn aim(&self, t: f32) -> f32 {
        self.raised(t, AIM)
    }

    /// How far the bow is drawn, 0 to 1.
    pub fn draw(&self, t: f32) -> f32 {
        self.raised(t, DRAW)
    }

    pub fn takes_aim(&self) -> bool {
        self.aim.is_some()
    }

    pub fn lower(&mut self) {
        self.aim = None;
    }

    pub fn hold_still(&mut self) {
        self.swing = None;
        self.lower();
    }

    /// With a spear, or a bow and arrows. Returns whether to stab or hit, and whether to throw it or shoot.
    fn take_aim(&mut self, input: &Input, with: Item) -> (bool, bool) {
        if self.aims_with.replace(with) != Some(with) {
            self.lower();
        }
        if input.dig {
            self.aim = match self.aim {
                _ if !self.dig_held => Some(0.0),
                aim => aim.map(|time| time + TICK),
            };
            return (false, false);
        }
        // Float sums fall a little short.
        self.aim.take().map_or((false, false), |time| (time < AIM - TICK / 2.0, time >= AIM - TICK / 2.0))
    }

    /// `again` is whether to start over once it's done.
    pub fn keep_swinging(&mut self, again: bool) {
        self.swing = go_on(self.swing).or_else(|| {
            self.both_swing = false;
            again.then_some(0.0)
        });
    }
}

/// How far a swing is after another tick, unless it's done.
pub(crate) fn go_on(swing: Option<f32>) -> Option<f32> {
    swing.map(|time| time + TICK).filter(|time| *time < SWING)
}

/// Something that a player does with their arm in a step, and which way they looked.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Blow {
    pub(crate) what: What,
    yaw: f32,
    pitch: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) enum What {
    /// Hit whoever is in reach.
    Strike,
    /// Throw this spear.
    Throw(Item),
    /// With the bow drawn this far, 0 to 1.
    Shoot(f32),
}

/// A blow that a client told of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Told {
    pub blow: Blow,
    pub from: Motion,
    /// How many ticks ago what they saw was.
    pub ago: u32,
}

/// What became of the arm in a tick.
pub(crate) struct Moved {
    /// Whether something is held that's thrown or shot with, so that nothing is dug with it.
    pub aims: bool,
    /// Whether to dig, or hit.
    pub digs: bool,
    /// Who's in reach of that.
    pub victim: Option<Victim>,
    pub blow: Option<Blow>,
}

/// Whether a client can say that its player hits, with so many seconds left until they can, and how many are then.
fn hits_again(left: f32) -> Option<f32> {
    (left <= EARLY).then_some(left + HIT_INTERVAL)
}

impl Sim {
    /// Move the player's arm for a tick.
    pub(crate) fn move_arm(&mut self, input: &Input) -> Moved {
        self.hands.arm.until_next_hit -= TICK;
        // Without arrows, a bow is like anything else.
        let has_arrows = self.inventory.count(Item::Arrow) > 0;
        let aims_with = self.inventory.held().filter(|&held| held.is_spear() || (held == Item::Bow && has_arrows));
        let drawn = self.hands.arm.draw(1.0);
        let (stabs, throws) = aims_with.map_or((false, false), |with| self.hands.arm.take_aim(input, with));
        if aims_with.is_none() || input.use_held {
            self.hands.arm.lower();
        }
        self.hands.arm.dig_held = input.dig;
        // They aren't dug with, as the button is held to throw or shoot.
        let digs = if aims_with.is_some() { stabs } else { input.dig };
        // Going over everyone takes long, so only if it matters.
        let victim = if digs { self.victim_in_reach() } else { None };
        let strikes = victim.is_some() && self.hands.arm.until_next_hit <= 0.0;
        let what = match aims_with {
            Some(Item::Bow) if throws => Some(What::Shoot(drawn)),
            Some(spear) if throws => Some(What::Throw(spear)),
            _ => strikes.then_some(What::Strike),
        };
        let swings = if victim.is_some() { strikes } else { digs || matches!(what, Some(What::Throw(_))) };
        self.hands.arm.keep_swinging(swings);
        if strikes {
            self.hands.arm.until_next_hit = HIT_INTERVAL;
            self.hands.arm.both_swing = self.inventory.second_knife().is_some();
        }
        let blow = what.map(|what| Blow { what, yaw: self.player.yaw, pitch: self.player.pitch });
        Moved { aims: aims_with.is_some(), digs, victim, blow }
    }

    /// For a client, after each step: the same, as far as its player can.
    pub(crate) fn blow_now(&mut self, input: &Input) -> Option<Blow> {
        if !self.is_up() || self.sleep.is_some() {
            self.hands.arm = Arm { dig_held: input.dig, ..Arm::default() };
            return None;
        }
        if self.line.is_some() {
            // That only pulls it out.
            self.hands.arm.dig_held = input.dig;
            self.hands.arm.keep_swinging(false);
            return None;
        }
        self.move_arm(input).blow
    }

    /// Do what the player does, to what they saw so many ticks ago.
    pub(crate) fn deal(&mut self, blow: &Blow, ago: u32) {
        match blow.what {
            What::Strike => {
                if let Some(victim) = self.victim_seen(ago) {
                    self.strike(victim);
                }
            }
            What::Throw(item) => self.throw_spear(item, ago),
            What::Shoot(drawn) => self.shoot(drawn, ago),
        }
    }

    /// The same for what the player's client said.
    pub(crate) fn deal_told(&mut self) {
        self.hands.owes = (self.hands.owes - TICK).max(0.0);
        for Told { blow, from, ago } in std::mem::take(&mut self.blows) {
            let is_right = match blow.what {
                What::Strike => match hits_again(self.hands.owes) {
                    Some(owes) => {
                        self.hands.owes = owes;
                        true
                    }
                    None => false,
                },
                What::Throw(item) => item.is_spear(),
                What::Shoot(drawn) => (0.0..=1.0).contains(&drawn) && self.inventory.count(Item::Bow) > 0,
            };
            if !is_right || !(blow.yaw + blow.pitch).is_finite() {
                continue;
            }
            let from = if from.is_near(self.player.pos) { from } else { Motion::of(&self.player) };
            self.standing(from, (blow.yaw, blow.pitch), |sim| sim.deal(&blow, ago.min(hindsight::MOST)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_can_be_told_of_unevenly_but_not_more_often() {
        // Each half a second, but every other is told of 0.3 seconds late.
        let (mut left, mut hits) = (0.0_f32, 0);
        for i in 0..20 {
            left = (left - if i % 2 == 0 { 0.8 } else { 0.2 }).max(0.0);
            if let Some(next) = hits_again(left) {
                (left, hits) = (next, hits + 1);
            }
        }
        assert_eq!(hits, 20);
        // Twice as often as they can.
        let (mut left, mut hits) = (0.0_f32, 0);
        for _ in 0..40 {
            left = (left - HIT_INTERVAL / 2.0).max(0.0);
            if let Some(next) = hits_again(left) {
                (left, hits) = (next, hits + 1);
            }
        }
        assert!(hits <= 22, "{hits}");
    }
}
