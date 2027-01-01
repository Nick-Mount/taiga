//! Where animals can be hit: about where they're drawn, which is longer than what of them bumps into things. Also all that can be
//! hit of animals, players, sleds and boats, for whoever wants to see that.

use crate::animals::{Animal, Kind};
use crate::body::Body;
use crate::shape::Part;
use crate::{Point, Sim};
use glam::{Quat, Vec3};

/// Farther than this from its feet, in blocks, nothing can be hit of an animal that `long` knows.
const FARTHEST: f32 = 3.5;

/// Part of an animal that sticks out of its body: from its middle to its side, from where up to where, and from where to
/// where along it, in sixteenths of a block, and up to where it is from the ground while it's asleep. It looks along -z.
type Out = (f32, [f32; 2], [f32; 2], f32);

/// From where to where along it the body of a grown animal is, how high that is while it's asleep, and what sticks out of it: heads and tails, but not
/// antlers or wings. A test compares it with how they're drawn. None is as long as it's wide, or has its own boxes.
fn long(kind: Kind, flying: bool) -> Option<([f32; 2], f32, &'static [Out])> {
    Some(match kind {
        Kind::Hare => ([-6.5, 5.2], 5.1, &[(1.7, [8.0, 12.0], [-4.2, -3.2], 5.1)]),
        Kind::Rat => ([-5.5, 8.5], 3.4, &[]),
        // Asleep, its tail is laid down.
        Kind::Chipmunk => ([-5.6, 9.8], 3.7, &[]),
        Kind::Squirrel => ([-5.8, 7.4], 5.7, &[(1.8, [8.0, 10.6], [4.2, 9.0], 9.7)]),
        Kind::Grouse => ([-6.4, 7.5], 6.1, &[]),
        Kind::Jay => ([-4.4, 5.6], 3.8, &[]),
        Kind::GreatTit | Kind::Warbler | Kind::Chaffinch | Kind::Robin => ([-3.1, 3.4], 3.1, &[]),
        // It stretches out its neck.
        Kind::Goose if flying => ([-6.4, 9.0], 10.5, &[(1.5, [6.3, 9.2], [-17.2, -5.0], 12.4)]),
        // It may sleep on the water, where it's higher up.
        Kind::Goose => ([-7.0, 9.0], 10.5, &[(1.5, [13.4, 16.4], [-10.2, -4.6], 12.4)]),
        Kind::Owl => ([-3.7, 3.0], 11.0, &[(2.8, [12.8, 14.6], [-2.0, -1.2], 12.6)]),
        Kind::Eagle => ([-7.3, 8.0], 8.8, &[]),
        Kind::Perch => ([-6.0, 7.2], 6.8, &[]),
        Kind::Pike => ([-15.5, 16.1], 8.6, &[]),
        Kind::Salmon => ([-11.5, 12.6], 7.8, &[(1.0, [8.0, 9.8], [-2.3, 0.9], 9.8)]),
        Kind::Deer => ([-12.0, 10.5], 8.5, &[(5.0, [16.0, 27.5], [-18.4, -7.0], 6.5)]),
        Kind::Sheep => ([-10.2, 8.2], 9.8, &[(4.5, [12.4, 18.2], [-14.8, -6.0], 8.3)]),
        Kind::Moose => (
            [-13.8, 15.0],
            18.3,
            &[(4.5, [19.5, 35.5], [-35.0, -11.2], 13.1), (8.4, [32.8, 35.5], [-19.5, -17.8], 12.5)],
        ),
        Kind::Wolf => {
            ([-8.0, 8.5], 9.2, &[(3.2, [9.5, 18.0], [-17.5, -7.5], 8.7), (1.5, [8.0, 11.5], [8.5, 18.0], 3.8)])
        }
        Kind::Bear => ([-11.0, 17.0], 16.0, &[(4.9, [12.5, 23.0], [-24.0, -10.0], 10.5)]),
        Kind::Beaver => ([-10.6, 8.5], 8.0, &[(3.2, [0.0, 4.0], [8.5, 18.5], 2.2)]),
        Kind::Beetle => ([-13.4, 8.2], 7.0, &[]),
        Kind::Salamander => ([-9.2, 15.0], 3.4, &[]),
        Kind::Bat | Kind::IceDragon | Kind::CaveSpider | Kind::FrostWalker => return None,
    })
}

/// A box that's turned around a point, and reaches this far from there before that.
#[derive(Clone, Copy, Debug)]
pub struct Hitbox {
    pub at: Point,
    pub turn: Quat,
    pub min: Vec3,
    pub max: Vec3,
}

impl Hitbox {
    /// Of one that has moved by this much since.
    fn of(body: Body, moved: Vec3) -> Self {
        let (min, max) = body.reaches();
        Self { at: body.pos + moved, turn: Quat::IDENTITY, min, max }
    }

    /// How far along a ray it's hit, if it is.
    fn hit(&self, from: Point, direction: Vec3) -> Option<f32> {
        let back = self.turn.inverse();
        let part = Part { min: self.min, max: self.max, capped: false };
        Some(part.hit(back * (from - self.at), back * direction)?.0)
    }

    /// From `at` to the ends of each of its edges.
    pub fn edges(&self) -> [[Vec3; 2]; 12] {
        // Each corner is a number, with a bit for each axis.
        let corner = |i: usize| {
            let is_far = glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0);
            self.turn * Vec3::select(is_far, self.max, self.min)
        };
        std::array::from_fn(|i| {
            let (axis, others) = (i / 4, i % 4);
            let from = [others << 1, others & 1 | (others & 2) << 1, others][axis];
            [corner(from), corner(from | 1 << axis)]
        })
    }
}

impl Animal {
    /// Whether it's drawn as it flies, and not only hops.
    pub fn is_flying(&self) -> bool {
        self.kind.flies() && self.airborne > 0.15 && !self.is_dead()
    }

    /// Whether it's drawn level: not on a trunk, as it leaps, as it stands up to eat from a bees' nest, or an owl in flight.
    fn is_level(&self) -> bool {
        let tilts = self.leap.is_some() || self.leaps_for_joy() || self.reaches(1.0).is_some();
        !self.is_on_trunk() && !tilts && !(self.kind == Kind::Owl && self.is_flying())
    }

    /// All that can be hit of it, if it's turned this way.
    fn hitboxes(&self, yaw: f32) -> Vec<Hitbox> {
        let Some(([front, back], lies, out)) =
            long(self.kind, self.is_flying()).filter(|_| self.is_level() && !self.is_chick())
        else {
            return self.bodies().map(|body| Hitbox::of(body, Vec3::ZERO)).collect();
        };
        let (turn, scale) = (Quat::from_rotation_y(-yaw), self.life.size(self.kind) / 16.0);
        let (min, max) = self.upright().reaches();
        let (min, max) = (min.with_z(min.z.min(front * scale)), max.with_z(max.z.max(back * scale)));
        let max = if self.asleep { max.with_y(lies * scale) } else { max };
        let body = Hitbox { at: self.pos, turn, min, max };
        let out = out.iter().map(|&(half, [low, high], [from, to], lies)| {
            // Asleep, it has its head on the ground.
            let [low, high] = if self.asleep { [0.0, lies] } else { [low, high] };
            let (min, max) = (Vec3::new(-half, low, from) * scale, Vec3::new(half, high, to) * scale);
            Hitbox { at: self.pos, turn, min, max }
        });
        std::iter::once(body).chain(out).collect()
    }

    /// How far along a ray any of it is hit, if it is and is turned this way. The direction is 1 long.
    pub(crate) fn hit_turned(&self, from: Point, direction: Vec3, yaw: f32) -> Option<f32> {
        // Most are nowhere near.
        if long(self.kind, false).is_some() && (self.pos - from).cross(direction).length() > FARTHEST {
            return None;
        }
        self.hitboxes(yaw).iter().filter_map(|b| b.hit(from, direction)).min_by(f32::total_cmp)
    }

    /// The same, as it's turned now.
    pub(crate) fn hit(&self, from: Point, direction: Vec3) -> Option<f32> {
        self.hit_turned(from, direction, self.yaw)
    }
}

impl Sim {
    /// All that there are but the player's own, where they're drawn `t` (0 to 1) of the way from the last tick to this one.
    pub fn hitboxes(&self, t: f32) -> Vec<Hitbox> {
        let flying = self.animals.flocks.iter().flat_map(|flock| &flock.geese);
        let animals = self.animals.living().chain(flying).flat_map(|animal| {
            let moved = animal.previous_pos.lerp(animal.pos, t) - animal.pos;
            animal.hitboxes(animal.yaw).into_iter().map(move |b| Hitbox { at: b.at + moved, ..b })
        });
        let players = self.others().filter(|p| p.is_up).flat_map(|p| {
            let pos = p.body().pos;
            let moved = p.was_at().lerp(pos, t) - pos;
            p.bodies().map(|body| Hitbox::of(body, moved)).collect::<Vec<_>>()
        });
        let sleds = self.sleds.iter().flat_map(|sled| {
            let (at, turn) = (sled.drawn(t).0, sled.turned(t));
            let boxes = sled.boxes([false; 2]).into_iter().flatten();
            boxes.map(move |(_, min, max)| Hitbox { at, turn, min, max })
        });
        let boats = self.boats.iter().flat_map(|boat| {
            let (at, yaw) = boat.drawn(t);
            let turn = boat.turn(yaw);
            boat.boxes().into_iter().map(move |(_, min, max)| Hitbox { at, turn, min, max })
        });
        animals.chain(players).chain(sleds).chain(boats).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether something that comes down so far ahead of its middle, and to its right, hits it.
    fn is_hit_from_above(animal: &Animal, ahead: f32, right: f32) -> bool {
        let (sin, cos) = animal.yaw.sin_cos();
        let to = Vec3::new(sin, 0.0, -cos) * ahead + Vec3::new(cos, 0.0, sin) * right;
        animal.hit(animal.pos + to + Vec3::Y * 9.0, Vec3::NEG_Y).is_some()
    }

    #[test]
    fn a_long_animal_is_hit_from_its_nose_to_its_tail_whichever_way_it_looks() {
        for yaw in [0.0, 0.8, 2.0, -1.6] {
            let mut wolf = Animal::at(Kind::Wolf, Vec3::Y * 100.0);
            (wolf.yaw, wolf.life.age) = (yaw, 1000.0);
            for (ahead, right, is_hit) in
                [(1.0, 0.0, true), (-1.0, 0.0, true), (1.2, 0.0, false), (0.0, 0.5, false), (1.0, 0.3, false)]
            {
                assert_eq!(is_hit_from_above(&wolf, ahead, right), is_hit, "{yaw}: {ahead} ahead, {right} aside");
            }
        }
    }

    #[test]
    fn what_passes_over_a_sleeping_animal_misses_it() {
        let mut deer = Animal::at(Kind::Deer, Vec3::Y * 100.0);
        deer.life.age = 1000.0;
        let mut is_hit = |asleep, ahead: f32, up: f32| {
            deer.asleep = asleep;
            deer.hit(deer.pos + Vec3::new(-5.0, up, -ahead), Vec3::X).is_some()
        };
        // Its head and its back, as it stands and as it lies.
        for (ahead, stands, lies) in [(1.0, 1.5, 0.2), (0.0, 1.0, 0.3)] {
            assert!(is_hit(false, ahead, stands) && !is_hit(true, ahead, stands), "{ahead} ahead");
            assert!(is_hit(true, ahead, lies), "{ahead} ahead");
        }
    }

    #[test]
    fn what_is_drawn_tilted_has_its_plain_box() {
        let is_plain = |kind, airborne, leap| {
            let mut animal = Animal::at(kind, Vec3::Y * 100.0);
            (animal.life.age, animal.airborne, animal.leap) = (1000.0, airborne, leap);
            let boxes = animal.hitboxes(0.8);
            boxes.len() == 1 && boxes[0].turn == Quat::IDENTITY
        };
        assert!(is_plain(Kind::Owl, 1.0, None) && !is_plain(Kind::Goose, 1.0, None));
        assert!(is_plain(Kind::Salmon, 0.0, Some(0.1)) && !is_plain(Kind::Salmon, 0.0, None));
    }

    #[test]
    fn nothing_that_can_be_hit_is_farther_off_than_is_looked_at() {
        for kind in Kind::ALL.into_iter().filter(|kind| long(*kind, false).is_some()) {
            let mut animal = Animal::at(kind, Vec3::Y * 100.0);
            animal.life.age = 1000.0;
            let far = |b: &Hitbox| b.min.abs().max(b.max.abs()).length();
            assert!(animal.hitboxes(0.0).iter().all(|b| far(b) < FARTHEST), "{kind:?}");
        }
    }

    #[test]
    fn a_box_has_twelve_edges() {
        let (min, max) = (Vec3::new(-1.0, 0.0, -2.0), Vec3::new(1.0, 5.0, 2.0));
        let hitbox = Hitbox { at: Point::ZERO, turn: Quat::IDENTITY, min, max };
        let edges = hitbox.edges();
        // Four along each axis, each as long as the box is.
        for (axis, along) in Vec3::AXES.into_iter().enumerate() {
            let same = edges.iter().filter(|[a, b]| b - a == along * (max - min)[axis]);
            assert_eq!(same.count(), 4);
        }
        let differ = |i: usize| edges[..i].iter().all(|other| *other != edges[i]);
        assert!((0..edges.len()).all(differ));
    }
}
