//! Where animals and players were not long ago. What a player sees is always a bit late, so what they hit goes by where the
//! others were in what they saw.

use crate::damage::Victim;
use crate::hash::HashMap;
use crate::{PlayerId, Point, Sim, TICK};
use glam::Vec3;
use std::collections::VecDeque;

/// How many ticks back it goes. If a player sees the world any later, they have to aim ahead.
pub(crate) const MOST: u32 = 45;
/// Only of animals this close to a player, in blocks: more than an arrow gets in that time.
const NEAR: f32 = 64.0;

/// Where everyone was after a tick.
#[derive(Default)]
struct Then {
    /// By tag.
    animals: HashMap<u32, Point>,
    players: Vec<(PlayerId, Point)>,
}

/// The last ticks, the newest at the end.
#[derive(Default)]
pub(crate) struct Hindsight(VecDeque<Then>);

impl Hindsight {
    /// This many ticks before the end of the last one.
    fn ago(&self, ticks: u32) -> Option<&Then> {
        self.0.get(self.0.len().checked_sub(1 + ticks as usize)?)
    }
}

impl Sim {
    /// After each tick.
    pub(crate) fn remember(&mut self) {
        let mut then =
            if self.past.0.len() > MOST as usize { self.past.0.pop_front() } else { None }.unwrap_or_default();
        then.animals.clear();
        let crowd = self.whereabouts();
        let near = self.animals.all.iter().filter(|a| a.tag != 0 && crowd.distance(a.pos.xz()) < NEAR);
        then.animals.extend(near.map(|a| (a.tag, a.pos)));
        then.players = self.everyone().map(|p| (p.id, p.body().pos)).collect();
        self.past.0.push_back(then);
    }

    /// From where they were so many ticks ago to where someone is now. Nowhere, if that isn't known.
    pub(crate) fn moved_since(&self, who: Victim, ago: u32) -> Vec3 {
        let Some(then) = self.past.ago(ago).filter(|_| ago > 0) else { return Vec3::ZERO };
        let moved = match who {
            Victim::Animal(i) => {
                let animal = &self.animals.all[i];
                then.animals.get(&animal.tag).map(|was| animal.pos - *was)
            }
            Victim::Player(id) => {
                let was = then.players.iter().find(|p| p.0 == id).map(|p| p.1);
                was.and_then(|was| Some(self.someone(id)?.body().pos - was))
            }
        };
        moved.unwrap_or(Vec3::ZERO)
    }
}

/// The same for what flies straight on at this speed.
pub(crate) fn flown_since(velocity: Vec3, ago: u32) -> Vec3 {
    velocity * ago as f32 * TICK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animals::Kind;
    use crate::{Animal, made};

    #[test]
    fn it_is_known_where_an_animal_was_but_not_from_too_long_ago() {
        let mut sim = made::sim(1, 1);
        let mut deer = Animal::at(Kind::Deer, sim.player.pos);
        deer.tag = 7;
        sim.animals.all = vec![deer];
        for _ in 0..3 * MOST {
            sim.animals.all[0].pos += Vec3::X * 0.125;
            sim.remember();
        }
        let since = |ago: u32| sim.moved_since(Victim::Animal(0), ago).x;
        assert_eq!([0, 1, 8, MOST].map(since), [0.0, 0.125, 1.0, MOST as f32 * 0.125]);
        assert_eq!(since(MOST + 1), 0.0);
    }

    #[test]
    fn who_was_in_reach_of_what_a_player_saw_is_hit() {
        let mut sim = made::sim(1, 1);
        let start = sim.player.pos + Vec3::X * 2.0;
        let mut deer = Animal::at(Kind::Deer, start);
        deer.tag = 7;
        sim.animals.all = vec![deer];
        for _ in 0..20 {
            sim.remember();
            sim.animals.all[0].pos += Vec3::Z * 0.2;
        }
        sim.player.look_at(start + Vec3::Y);
        assert_eq!([0, 19].map(|ago| sim.victim_seen(ago)), [None, Some(Victim::Animal(0))]);
    }
}
