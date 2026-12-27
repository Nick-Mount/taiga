//! Checks how much it changes that land is only simulated where there's noticeable extra heat: the same is worked out a second
//! time, for all land around rooms and fires, from the same world, weather and whatever gives off heat. What becomes of that
//! changes nothing in the world. `sim/examples/heat.rs` does this in a saved world.

use super::Heat;
use super::blocks::cells;
use super::passing::material;
use crate::chunk::SIZE;
use crate::{ChunkPos, Sim, World};
use glam::IVec3;

/// How far off heat is from what it would be with nothing left out, in degrees.
#[derive(Clone, Copy, Default, Debug)]
pub struct Off {
    /// How many rooms there are, and how far off the air in those is: on average, and at most.
    pub rooms: usize,
    pub air: f32,
    pub most_air: f32,
    /// How far off the extra heat of blocks is: of the one that's the farthest off, and how many are by half a degree or more.
    pub most_block: f32,
    pub blocks_off: usize,
    /// How many cubes are simulated, and how many with nothing left out.
    pub cubes: usize,
    pub all_cubes: usize,
}

impl Heat {
    /// The same, as warm as it is now, with nothing left out from now on.
    fn to_full(&self) -> Self {
        let mut full = Self::default();
        (full.blocks.is_full, full.blocks.sections) = (true, self.blocks.sections.clone());
        full
    }

    fn off_from(&self, full: &Self, world: &World) -> Off {
        let is_loaded = |s: &&IVec3| world.chunk(ChunkPos::new(s.x, s.z)).is_some();
        let count = |heat: &Self| heat.blocks.sections.keys().filter(is_loaded).count();
        let mut off = Off { cubes: count(self), all_cubes: count(full), ..Off::default() };
        for room in self.rooms() {
            let same = room.cells.iter().next().and_then(|&p| full.room_temperature(p));
            let Some(air) = same.map(|t| (t - room.temperature).abs()) else { continue };
            off.rooms += 1;
            off.air += air;
            off.most_air = off.most_air.max(air);
        }
        off.air /= off.rooms.max(1) as f32;
        for &s in full.blocks.sections.keys().filter(is_loaded) {
            for p in cells(0, SIZE).map(|c| s * SIZE + c) {
                if world.at(p).and_then(material).is_none() {
                    continue;
                }
                // Not how warm they are: what isn't simulated doesn't get warm in the sun, wherever that is.
                let by = (self.blocks.extra_at(p) - full.blocks.extra_at(p)).abs();
                off.most_block = off.most_block.max(by);
                off.blocks_off += usize::from(by >= 0.5);
            }
        }
        off
    }
}

impl Sim {
    /// From now on, also work out heat with nothing left out.
    pub fn check_heat(&mut self) {
        self.full_heat = Some(Box::new(self.heat.to_full()));
    }

    /// How far off heat is from that, if it's being worked out.
    pub fn heat_off(&self) -> Option<Off> {
        self.full_heat.as_ref().map(|full| self.heat.off_from(full, &self.world))
    }
}

#[cfg(test)]
mod tests {
    use crate::made;
    use crate::{Block, HEAT_TICKS, TICK};
    use glam::IVec3;

    #[test]
    fn a_house_is_as_warm_as_with_nothing_left_out() {
        let mut sim = made::sim(1, 2);
        let fire = sim.world.prepare(8, 8).floor().as_ivec3() + IVec3::Y * 2;
        for c in super::cells(-3, 4) {
            let block = if c.abs().max_element() == 3 { Block::Planks } else { Block::Air };
            sim.world.set(fire + c, block);
        }
        sim.world.set(fire, Block::LitCampfire);
        sim.fires.insert(fire, 10_000.0);
        sim.check_heat();
        for _ in 0..300 * 60 / HEAT_TICKS {
            sim.pass_heat(HEAT_TICKS as f32 * TICK);
        }
        let off = sim.heat_off().expect("it's worked out");
        assert!(off.rooms > 0 && off.cubes < off.all_cubes, "{off:?}");
        assert!(off.most_air < 0.5 && off.most_block < 1.0, "{off:?}");
    }
}
