//! What tame animals are called, just above them, and what they're missing, on a sign above that: a picture of hay if one is hungry, and otherwise of the bed
//! that one without any needs.

use crate::animals;
use crate::hud;
use crate::light::Lights;
use crate::mesh::{Lit, Vertex, add_box};
use crate::models::Model;
use crate::perspective::Viewpoint;
use crate::textures;
use glam::{Mat3, Vec3};
use taiga_sim::{Animal, Item, Point, Sim};

/// How far off they're drawn, in blocks.
const SEEN: f32 = 24.0;
/// How far over an animal its name is, or its sign if it has none, and how far that is over its name, in blocks.
const GAP: f32 = 0.06;
/// How big half of a sign and the picture on it are, in blocks.
const SIGN: Vec3 = Vec3::new(0.21, 0.21, 0.01);
const PICTURE: f32 = 0.34;

/// What an animal needs most, if anything.
fn need(animal: &Animal) -> Option<Item> {
    let bed = || animal.kind.needs_bed().filter(|_| animal.wants_bed()).map(Item::Block);
    animal.wants_food().then_some(Item::Fiber).or_else(bed)
}

/// Where things are on the screen. Names are as big there however far off they are, unlike signs.
pub struct Screen {
    eye: Point,
    ahead: Vec3,
    /// Which way is up on it.
    up: Vec3,
    /// How big a unit of `hud::Painter` is one block ahead, in blocks.
    unit: f32,
}

impl Screen {
    /// The field of view is in degrees, from top to bottom, and the window in pixels.
    pub fn new(view: &Viewpoint, field_of_view: f32, window: (u32, u32)) -> Self {
        let ahead = view.direction;
        let up = ahead.cross(Vec3::Y).cross(ahead).try_normalize().unwrap_or(Vec3::Y);
        let unit = 2.0 * (field_of_view / 2.0).to_radians().tan() / hud::Painter::new(window).size.y;
        Self { eye: view.eye, ahead, up, unit }
    }

    /// Where the name goes of an animal whose top is here, and the middle of its sign, which is higher if it has a name.
    fn over(&self, top: Point, is_named: bool) -> (Point, Point) {
        let unit = self.unit * (top - self.eye).dot(self.ahead).max(0.0);
        let (above, below) = hud::NAME_REACHES;
        let name = top + self.up * (GAP + below * unit);
        let under_sign = if is_named { name + self.up * above * unit } else { top };
        (name, under_sign + self.up * (GAP + SIGN.y))
    }
}

/// What tame animals that the eye can see are called, and where that goes, from the eye.
pub fn names(sim: &Sim, screen: &Screen, t: f32) -> Vec<(Vec3, String)> {
    let eye = screen.eye;
    let named = sim.animals.all.iter().filter_map(|animal| Some((animal, sim.name_of(animal)?)));
    let placed = named.filter_map(|(animal, name)| {
        let (pos, height) = (animal.previous_pos.lerp(animal.pos, t), animal.size().1);
        let is_seen = pos.distance(eye) < SEEN && sim.is_clear(eye, pos + Vec3::Y * height * 0.8);
        is_seen.then(|| (screen.over(animals::top(sim, animal, t), true).0 - eye, name.into()))
    });
    placed.collect()
}

/// They face the eye.
pub fn paint(sim: &Sim, lights: &Lights, screen: &Screen, t: f32) -> Vec<Vertex> {
    let mut out = Vec::new();
    for animal in &sim.animals.all {
        let pos = animal.previous_pos.lerp(animal.pos, t);
        if let Some(item) = need(animal).filter(|_| pos.distance(screen.eye) < SEEN) {
            let (_, at) = screen.over(animals::top(sim, animal, t), sim.name_of(animal).is_some());
            let to = screen.eye - at;
            let turn = Mat3::from_rotation_y(to.x.atan2(to.z));
            let lit = Lit { shade: 1.0, level: lights.at(at.raw()) };
            paint_sign(&mut out, item, lit, |p| at.raw() + turn * p);
        }
    }
    out
}

fn paint_sign(out: &mut Vec<Vertex>, item: Item, lit: Lit, place: impl Fn(Vec3) -> Vec3) {
    add_box(out, -SIGN, SIGN, textures::LINEN, lit, &place);
    let front = Vec3::Z * SIGN.z;
    Model::picture(item).paint(out, lit, |p| place(front + p * PICTURE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use taiga_sim::Block;
    use taiga_sim::animals::Kind;

    fn of(kind: Kind, tame: bool, food: f32) -> Animal {
        let mut animal = Animal::at(kind, Vec3::ZERO);
        (animal.life.tame, animal.food) = (tame, food);
        animal
    }

    #[test]
    fn a_name_is_just_above_an_animal_and_its_sign_above_that() {
        for (far, down) in [(2.0, 0.0), (2.0, 1.2), (10.0, 0.4), (SEEN, 0.0)] {
            let (up, ahead) = (Mat3::from_rotation_x(-down) * Vec3::Y, Mat3::from_rotation_x(-down) * Vec3::NEG_Z);
            let screen = Screen { eye: Point::ZERO, ahead, up, unit: 0.004 };
            let top = Point::ZERO + ahead * far;
            let (name, sign) = screen.over(top, true);
            let unit = screen.unit * far;
            let bottom = (name - top).dot(up) - hud::NAME_REACHES.1 * unit;
            assert!(bottom > 0.0 && bottom < 0.1, "{far} off, it's {bottom} over it");
            let between = (sign - name).dot(up) - SIGN.y - hud::NAME_REACHES.0 * unit;
            assert!(between > 0.0 && between < 0.1, "{far} off, the sign is {between} over the name");
            let (_, alone) = screen.over(top, false);
            assert!((alone - top).dot(up) - SIGN.y < 0.1, "nothing is between");
        }
    }

    #[test]
    fn only_tame_ones_without_a_bed_need_one() {
        assert_eq!(need(&of(Kind::Deer, false, 0.8)), None);
        let mut deer = of(Kind::Deer, true, 0.8);
        assert_eq!(need(&deer), Some(Item::Block(Block::LargeBed)));
        deer.health = 0.0;
        assert_eq!(need(&deer), None);
        assert_eq!(need(&of(Kind::Goose, true, 0.8)), Some(Item::Block(Block::SmallBed)));
    }

    #[test]
    fn only_tame_ones_that_are_hungry_need_food_and_that_comes_first() {
        for kind in [Kind::Deer, Kind::Goose, Kind::Hare] {
            assert!(kind.likes(Item::Fiber));
            assert_eq!(need(&of(kind, false, 0.1)), None, "it's wild");
            let mut animal = of(kind, true, 0.1);
            assert_eq!(need(&animal), Some(Item::Fiber));
            animal.food = 0.7;
            assert_eq!(need(&animal), kind.needs_bed().map(Item::Block), "it has eaten");
            (animal.food, animal.health) = (0.1, 0.0);
            assert_eq!(need(&animal), None, "it's dead");
        }
    }
}
