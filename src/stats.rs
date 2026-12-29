//! What's said of an item that's pointed at, in the inventory and the recipe book: pictures of how much it insulates,
//! protects, weighs and burns, and numbers while shift is held.

use crate::hud::{self, AGE_BAR, LETTER, PIP, PIPS, Painter, WHITE};
use crate::textures::{self, Symbol, symbol};
use glam::Vec2;
use taiga_sim::food::Batch;
use taiga_sim::{DAY, HEAVIEST, Item, Metal, heat};

/// How high a row is.
const ROW: f32 = 14.0;
/// How many flames there are in a row of them.
const FLAMES: u8 = 6;

#[derive(PartialEq, Debug)]
enum Picture {
    /// This many of the same picture, by its layer, of which this much is filled, 0 to 1.
    Pips(u16, u8, f32),
    /// How much is left, 0 to 1.
    Bar(f32),
}

impl Picture {
    fn width(&self) -> f32 {
        match *self {
            Picture::Pips(_, count, _) => f32::from(count) * PIP + 4.0,
            Picture::Bar(_) => AGE_BAR.x + 6.0,
        }
    }
}

/// Rows of pictures, with a number next to some.
pub struct Stats(Vec<(Picture, String)>);

impl Stats {
    /// Of so many of an item.
    pub fn of(item: Item, count: u32, numbers: bool) -> Self {
        let block = if let Item::Block(block) = item { heat::insulation(block) } else { None };
        let number = |text: String| if numbers { text } else { String::new() };
        let some = |share: f32| Some(share).filter(|&share| share > 0.0);
        let pips = |picture: u16, share: f32| (Picture::Pips(picture, PIPS, share.min(1.0)), String::new());
        let mut rows = Vec::new();
        // The same pictures as above the vitals, which these add up to.
        rows.extend(some(item.insulation()).map(|share| pips(textures::icon(Item::Leather), share)));
        rows.extend(some(item.protection()).map(|share| pips(textures::icon(Item::Armor(Metal::Iron)), share)));
        let heavy = f32::from(item.heaviness()) / f32::from(HEAVIEST);
        rows.push((Picture::Pips(symbol(Symbol::Weight), HEAVIEST, heavy), number(weighs(item.weight(), count))));
        let fire = |burns| Picture::Pips(symbol(Symbol::Fire), FLAMES, (flames(burns) / f32::from(FLAMES)).min(1.0));
        rows.extend(item.fuel().map(|burns| (fire(burns), number(time(burns)))));
        // Walls are compared to other walls, not to clothes.
        rows.extend(block.map(|share| pips(symbol(Symbol::Insulation), share)));
        Self(rows)
    }

    /// The same of what's just been made, where it's this warm.
    pub fn of_new((item, count): (Item, u32), temperature: f32, numbers: bool) -> Self {
        let mut stats = Self::of(item, count, numbers);
        if numbers {
            if let Some(uses) = item.durability() {
                stats.add_wear(item, uses);
            }
            if item.keeps().is_some() {
                let lasts = Batch { rot: 0.0, count }.lasts(item, temperature);
                stats.0.push((Picture::Bar(1.0), keeps(lasts)));
            }
        }
        stats
    }

    /// How much more it can be used, as in `Item::durability`.
    pub fn add_wear(&mut self, item: Item, left: u32) {
        let share = item.durability().map_or(1.0, |all| left as f32 / all as f32);
        self.0.push((Picture::Bar(share), uses(item, left)));
    }

    pub fn size(&self) -> Vec2 {
        let width = |(picture, number): &(Picture, String)| picture.width() + number.len() as f32 * LETTER;
        Vec2::new(self.0.iter().map(width).fold(0.0, f32::max), self.0.len() as f32 * ROW)
    }

    pub fn paint(&self, ui: &mut Painter, at: Vec2) {
        for (row, (picture, number)) in self.0.iter().enumerate() {
            let at = at + Vec2::Y * ROW * row as f32;
            match *picture {
                Picture::Pips(layer, count, filled) => hud::pip_row(ui, at, layer, count, filled),
                Picture::Bar(left) => hud::bar(ui, at + Vec2::Y * 3.0, left, hud::how_good(left)),
            }
            ui.text(at.x + picture.width(), at.y + 2.0, number, WHITE);
        }
    }
}

/// How many flames stand for how long something burns, in seconds: one for a stick, and one more each time that it's twice as
/// long. What burns shorter than a stick has a part of one.
fn flames(burns: f32) -> f32 {
    let sticks = burns / Item::Stick.fuel().expect("sticks burn");
    if sticks < 1.0 { sticks } else { 1.0 + sticks.log2() }
}

/// A number with up to two decimals.
fn short(number: f32) -> String {
    format!("{number:.2}").trim_end_matches('0').trim_end_matches('.').into()
}

fn weighs(one: f32, count: u32) -> String {
    let all = short(one * count as f32);
    if count > 1 { format!("{all} ({} each)", short(one)) } else { all }
}

/// How long some seconds are in the game, by its clock.
fn time(seconds: f32) -> String {
    let hours = seconds / DAY as f32 * 24.0;
    // To a tenth of a day, which only matters for the first ten.
    let days = if hours < 240.0 { (hours / 2.4).round() / 10.0 } else { (hours / 24.0).round() };
    match hours {
        _ if days == 1.0 => "1 day".into(),
        h if h >= 24.0 => format!("{days} days"),
        h if h >= 1.0 => format!("{h:.0} h"),
        h => format!("{:.0} min", h * 60.0),
    }
}

/// How long food lasts, by `Batch::lasts`.
pub fn keeps(seconds: f32) -> String {
    if seconds.is_finite() { time(seconds) } else { "frozen".into() }
}

/// How much more something can be used, in what wears it.
fn uses(item: Item, left: u32) -> String {
    match item {
        Item::Bow => format!("{left} arrows"),
        Item::FishingRod => format!("{left} fish"),
        Item::Shears => format!("{left} fleeces"),
        // They only wear while they're of use.
        Item::Skis => format!("{} on snow", time(left as f32)),
        _ if item.clothes().is_some() => format!("{} in the cold", time(left as f32)),
        // It's in tenths.
        Item::Armor(_) => format!("{} damage", left.div_ceil(10)),
        _ if item.torch().is_some() => time(left as f32),
        _ => format!("{left} uses"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taiga_sim::methods::METHODS;
    use taiga_sim::{Block, RECIPES, Recipe, TORCH};

    #[test]
    fn times_are_by_the_clock_of_the_game() {
        let day = DAY as f32;
        let times = [day / 48.0, day / 6.0, day, day * 1.1, day * 2.5, day * 30.0].map(time);
        assert_eq!(times, ["30 min", "4 h", "1 day", "1.1 days", "2.5 days", "30 days"]);
        assert_eq!(keeps(f32::INFINITY), "frozen");
    }

    #[test]
    fn a_stack_says_what_one_weighs_too() {
        assert_eq!(
            [(0.3, 1), (0.3, 10), (0.01, 5)].map(|(w, n)| weighs(w, n)),
            ["0.3", "3 (0.3 each)", "0.05 (0.01 each)"]
        );
    }

    #[test]
    fn wear_is_in_what_wears_it() {
        let counted = [Item::Bow, Item::FishingRod, Item::Shears, Item::Armor(Metal::Copper), Item::Hatchet];
        let said = counted.map(|item| uses(item, 960));
        assert_eq!(said, ["960 arrows", "960 fish", "960 fleeces", "96 damage", "960 uses"]);
        let timed = [Item::FurCoat, Item::Skis, TORCH].map(|item| uses(item, 960));
        assert_eq!(timed, ["1 day in the cold", "1 day on snow", "1 day"]);
    }

    #[test]
    fn a_flame_more_burns_twice_as_long() {
        let stick = Item::Stick.fuel().unwrap();
        assert_eq!([0.5, 1.0, 2.0, 4.0, 8.0].map(|sticks| flames(sticks * stick)), [0.5, 1.0, 2.0, 3.0, 4.0]);
        // Coal is the best of what's burned on purpose, and nearly fills the row.
        let coal = flames(Item::Coal.fuel().unwrap());
        assert!((f32::from(FLAMES) - 1.0..=f32::from(FLAMES)).contains(&coal), "{coal}");
    }

    #[test]
    fn there_is_something_to_say_of_everything() {
        let made = RECIPES.iter().flat_map(Recipe::items).chain(METHODS.iter().map(|m| m.makes().0));
        let blocks = Block::ALL.iter().filter(|&&b| b != Block::Air).map(|&b| Item::Block(b));
        for item in made.chain(Item::metals()).chain(blocks) {
            let rows = Stats::of_new((item, 1), 15.0, true).0;
            let is_right = |(picture, _): &(Picture, String)| match *picture {
                Picture::Pips(_, _, filled) => filled > 0.0 && filled <= 1.0,
                Picture::Bar(left) => left == 1.0,
            };
            assert!(!rows.is_empty() && rows.iter().all(is_right), "{item:?}: {rows:?}");
        }
    }

    #[test]
    fn numbers_are_only_there_when_asked_for() {
        let numbers = |shown| {
            let rows = Stats::of_new((Item::Block(Block::Planks), 4), 15.0, shown).0;
            rows.into_iter().map(|row| row.1).filter(|n| !n.is_empty()).collect::<Vec<_>>()
        };
        assert!(numbers(false).is_empty());
        assert_eq!(numbers(true), ["4 (1 each)", "1 h"]);
    }
}
