//! The heat of blocks around rooms and fires, each with its own temperature. Once a second, a sweep passes heat between all of
//! them. That's too much for one tick, so each does a share of it, going by how warm everything was when the sweep began. What
//! comes of it only counts once all of that is done, so it's the same as if it were done at once. What's around burrows of wild
//! animals is only in every other sweep, as there are many, and each has a lot of land around it.

use super::ABSOLUTE_ZERO;
use super::ground::GroundIn;
use super::passing::{AIR_RESISTANCE, material, passes, under_snow};
use super::rooms::Room;
use crate::chunk::{HEIGHT, SIZE, all_columns};
use crate::hash::{HashMap, HashSet};
use crate::places::Places;
use crate::torus::{off, settle_chunk};
use crate::{Block, ChunkPos, Weather, World};
use glam::IVec3;
use std::borrow::Cow;

/// Seconds between sweeps over the blocks.
pub(super) const SWEEP: f32 = 1.0;
/// How far around rooms blocks are simulated, at least, and for how many sweeps after there's no room.
pub(super) const MARGIN: i32 = 5;
const KEPT: u32 = 1000;
/// Over how many ticks a sweep is spread. It has to be done before the next.
pub(super) const SPREAD: usize = 50;
/// How many sweeps there are between looking whether one that's near no room is as warm by now as if it had never been, give
/// or take so many degrees. Then it isn't kept. Trees are up to about 5 degrees behind the weather by themselves.
const LOOKS: u32 = 60;
const SETTLED: f32 = 5.0;
/// How many sweeps there are between looking at the blocks in one again even if none of them changed: where the ground begins
/// is only noticed when it's a chunk's turn, some time after it's dug or filled up.
const LOOKS_ANYWAY: u32 = 30;
/// How many sweeps there are from one that a slow section is in to the next.
const SLOW: u32 = 2;

/// A temperature as it's stored: in steps of 1/512 of a degree, from -64 degrees. What's colder is less than 0, as an `i32`.
pub(super) fn pack(temperature: f32) -> u32 {
    // Quicker than `round`, for what's over 0.
    const OVER: f32 = 256.0;
    (((temperature.max(ABSOLUTE_ZERO) + 64.0 + OVER) * 512.0 + 0.5) as i32 - OVER as i32 * 512) as u32
}

pub(super) fn unpack(stored: u32) -> f32 {
    stored as i32 as f32 / 512.0 - 64.0
}

/// The temperature of everything in a cube of `SIZE`. Where there's air, what that was in the last sweep.
pub(super) struct Section {
    pub(super) temperatures: Vec<u32>,
    /// Sweeps since it was last near a room.
    pub(super) unused: u32,
    /// Whether it's only in some sweeps. That stays so once nothing is there anymore.
    pub(super) is_slow: bool,
}

impl Section {
    /// Whether nothing in it is warmer or colder than if nothing had ever heated it.
    fn is_settled(&self, world: &World, weather: &Weather, s: IVec3) -> bool {
        let is_usual = |p: IVec3| (unpack(self.temperatures[index(p)]) - world.unheated(weather, p)).abs() < SETTLED;
        // What isn't loaded can't be told.
        let is_there = world.chunk(ChunkPos::new(s.x, s.z)).is_some();
        let holds = |p: IVec3| world.at(p).is_some_and(|b| material(b).is_some());
        is_there && cells(0, SIZE).map(|c| s * SIZE + c).filter(|p| holds(*p)).all(is_usual)
    }
}

pub(super) const CELLS: usize = (SIZE * SIZE * SIZE) as usize;

pub(super) fn section_of(p: IVec3) -> IVec3 {
    settled(p.div_euclid(IVec3::splat(SIZE)))
}

pub(super) fn settled(section: IVec3) -> IVec3 {
    let pos = settle_chunk(ChunkPos::new(section.x, section.z));
    IVec3::new(pos.x, section.y, pos.z)
}

pub(super) fn index(p: IVec3) -> usize {
    let p = p.rem_euclid(IVec3::splat(SIZE));
    ((p.x * SIZE + p.z) * SIZE + p.y) as usize
}

/// Whether it's a section's turn for what's done every so many sweeps, so that it's not all in the same one.
fn is_turn(s: IVec3, sweep: u32, every: u32) -> bool {
    sweep.wrapping_add(s.dot(IVec3::new(1, 7, 31)) as u32).is_multiple_of(every)
}

/// All cells of a cube from `from` up to `to`, without it.
pub(super) fn cells(from: i32, to: i32) -> impl Iterator<Item = IVec3> {
    let along = move || from..to;
    along().flat_map(move |x| along().flat_map(move |z| along().map(move |y| IVec3::new(x, y, z))))
}

/// The heat of blocks, wherever it's simulated.
#[derive(Default)]
pub(super) struct Blocks {
    /// By where they are in the middle of the world, counted in sections.
    pub(super) sections: HashMap<IVec3, Section>,
    sweep: Sweep,
    /// How many of those began.
    sweeps: u32,
    /// What the blocks in and around each section are like.
    known: HashMap<IVec3, Known>,
}

/// A sweep that's under way. Everything in it is by section.
#[derive(Default)]
struct Sweep {
    /// Those whose turn is still to come, and how many have it in each tick.
    left: Vec<IVec3>,
    share: usize,
    /// What the temperatures in the others become.
    done: HashMap<IVec3, Vec<u32>>,
    /// The heat that blocks get from flames and from the sun, per second.
    gains: HashMap<IVec3, Vec<(usize, f32)>>,
    /// The cells of rooms in it and right beside it, and how warm they are.
    airs: HashMap<IVec3, Vec<(IVec3, f32)>>,
}

/// How many sections that nobody waits for begin to be simulated each time that heat goes on, every `HEAT_TICKS`. Working out
/// how warm all of one is takes long.
const NEW: usize = 2;

/// A section, and the cells around it.
const PADDED: i32 = SIZE + 2;

fn padded(p: IVec3) -> usize {
    (((p.x + 1) * PADDED + p.z + 1) * PADDED + p.y + 1) as usize
}

const ALL_PADDED: usize = PADDED.pow(3) as usize;

/// Where it's looked up how warm a cell is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Source {
    /// It's up to the weather.
    Outdoors,
    /// It's air that may be as warm as the ground around it.
    Underground,
    /// That's up to `water.rs`.
    Water,
    Block,
    /// The same, but never over 0.
    Ice,
}

/// What's known of the cells of a section and those around it by the blocks there. Looking at all of them takes most of the
/// time of a sweep, so it's kept until any change.
#[derive(Clone, PartialEq, Debug)]
struct Known {
    like: Like,
    /// Heat it takes to warm each by a degree. Air and water have no end of it, as what becomes of those isn't up to sweeps.
    mass: Vec<f32>,
    /// What each keeps in, from its middle to its faces.
    resistance: Vec<f32>,
    source: Vec<Source>,
}

/// As long as this is the same, so are the blocks in a chunk and in those on its four sides, and the snow and water around
/// those.
type Like = [Option<(u64, u64)>; 5];

fn like(world: &World, s: IVec3) -> Like {
    [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].map(|(x, z)| {
        let pos = settle_chunk(ChunkPos::new(s.x + x, s.z + z));
        Some((world.chunk(pos)?.stamp(), world.stirred.get(&pos).copied().unwrap_or(0)))
    })
}

impl Known {
    fn of(world: &World, s: IVec3) -> Self {
        let mut known = Self {
            like: like(world, s),
            mass: vec![f32::INFINITY; ALL_PADDED],
            resistance: vec![AIR_RESISTANCE; ALL_PADDED],
            source: vec![Source::Outdoors; ALL_PADDED],
        };
        for (c, ys) in touching() {
            let bottom = s * SIZE + c;
            let blocks = world.chunk(ChunkPos::of_block(bottom.x, bottom.z)).map(|c| c.column(bottom.x, bottom.z));
            let top = world.ground_in(bottom.x, bottom.z).map(|g| g.column.top);
            for y in ys {
                let p = bottom + IVec3::Y * y;
                // What's above the world is air.
                let block = match usize::try_from(p.y) {
                    Ok(y) => blocks.map(|b| b.get(y).copied().unwrap_or_default()),
                    Err(_) => None,
                };
                let block = block.unwrap_or(Block::Stone);
                let around = world.around(p, block);
                let block = around.unwrap_or(block);
                let (mass, resistance, source) = match material(block) {
                    None => {
                        let snow = block.lying_snow().map_or(0.0, |(layers, _)| f32::from(layers));
                        let is_underground = top.is_some_and(|top| p.y <= top);
                        let source = if is_underground { Source::Underground } else { Source::Outdoors };
                        (f32::INFINITY, under_snow(snow), source)
                    }
                    Some(m) if block.is_water() || around.is_some() => (f32::INFINITY, m.resistance(), Source::Water),
                    Some(m) => {
                        let source = if block.is_any_ice() { Source::Ice } else { Source::Block };
                        (m.mass, m.resistance(), source)
                    }
                };
                let i = padded(c + IVec3::Y * y);
                (known.mass[i], known.resistance[i], known.source[i]) = (mass, resistance, source);
            }
        }
        known
    }
}

/// How much warmer a block gets in some seconds, by the heat it gets per second, and how much passes between it and what it
/// touches per degree of difference. It gets no further than to where as much goes out as comes in, or else light things would
/// swing back and forth in long steps.
fn gets_warmer(heat: f32, passes: f32, mass: f32, seconds: f32) -> f32 {
    heat * (seconds / mass).min(1.0 / passes)
}

/// The columns of a section and those around it, and which cells of each it has or touches. Nothing touches the edges.
fn touching() -> impl Iterator<Item = (IVec3, std::ops::Range<i32>)> {
    let within = |v: i32| (0..SIZE).contains(&v);
    let columns = (-1..=SIZE).flat_map(|x| (-1..=SIZE).map(move |z| IVec3::new(x, 0, z)));
    columns.filter_map(move |c| match (within(c.x), within(c.z)) {
        (true, true) => Some((c, -1..SIZE + 1)),
        (false, false) => None,
        _ => Some((c, 0..SIZE)),
    })
}

/// The cells of a section, and those around it, as a sweep sees them. For `mass` and `resistance`, see `Known`.
struct Grid<'a> {
    mass: Cow<'a, [f32]>,
    resistance: Cow<'a, [f32]>,
    temperature: Vec<f32>,
}

/// Those that are simulated for what's in these cells.
fn sections_around<'a>(all: impl Iterator<Item = &'a IVec3>) -> HashSet<IVec3> {
    let corners = all.flat_map(|&p| cells(0, 2).map(move |c| section_of(p + (c * 2 - 1) * MARGIN)));
    corners.filter(|s| (0..HEIGHT / SIZE).contains(&s.y)).collect()
}

impl Blocks {
    pub(super) fn at(&self, p: IVec3) -> Option<f32> {
        self.sections.get(&section_of(p)).map(|s| unpack(s.temperatures[index(p)]))
    }

    /// Change how warm a cell is, also in the sweep that's under way.
    pub(super) fn change(&mut self, p: IVec3, to: impl Fn(f32) -> f32) {
        let s = section_of(p);
        let now = self.sections.get_mut(&s).map(|section| &mut section.temperatures);
        for temperatures in now.into_iter().chain(self.sweep.done.get_mut(&s)) {
            let temperature = &mut temperatures[index(p)];
            *temperature = pack(to(unpack(*temperature)));
        }
    }

    /// Start simulating what's around rooms, and around fires and the like that aren't in one. That's at once for those and
    /// the rooms with any of the cells `at_once` in them, and only some at a time for the rest, like burrows.
    pub(super) fn cover(
        &mut self,
        world: &World,
        rooms: &[Room],
        open_fires: &[IVec3],
        at_once: &[IVec3],
        weather: &Weather,
    ) {
        let (first, rest): (Vec<_>, Vec<_>) = rooms.iter().partition(|r| at_once.iter().any(|p| r.cells.contains(p)));
        let first = sections_around(first.iter().flat_map(|r| &r.cells).chain(open_fires));
        let rest = sections_around(rest.iter().flat_map(|r| &r.cells));
        let rest = rest.difference(&first).map(|s| (*s, false));
        let mut new = 0;
        for (s, is_first) in first.iter().map(|s| (*s, true)).chain(rest) {
            if let Some(section) = self.sections.get_mut(&s) {
                section.unused = 0;
            } else if (is_first || new < NEW) && world.chunk(ChunkPos::new(s.x, s.z)).is_some() {
                new += usize::from(!is_first);
                let temperatures = cells(0, SIZE).map(|c| pack(world.unheated(weather, s * SIZE + c))).collect();
                self.sections.insert(s, Section { temperatures, unused: 0, is_slow: false });
            }
        }
    }

    /// Have only some sweeps go over what's around these cells of burrows, unless it's also around those of others.
    pub(super) fn slow_down<'a>(
        &mut self,
        burrows: impl Iterator<Item = &'a IVec3>,
        others: impl Iterator<Item = &'a IVec3>,
    ) {
        for (around, is_slow) in [(sections_around(burrows), true), (sections_around(others), false)] {
            for s in around {
                if let Some(section) = self.sections.get_mut(&s) {
                    section.is_slow = is_slow;
                }
            }
        }
    }

    /// Start to pass heat between rooms and the blocks around them, and from block to block. The last sweep has to be finished.
    /// `caught` is what blocks get from flames, per second, and `sunlit` from the sun, by section.
    pub(super) fn sweep(
        &mut self,
        world: &World,
        rooms: &mut [Room],
        caught: &Places<IVec3, f32>,
        sunlit: Vec<(IVec3, Vec<(usize, f32)>)>,
        weather: &Weather,
    ) {
        for room in rooms.iter_mut() {
            room.sweep(world, self, weather);
        }
        self.sections.retain(|&s, section| {
            section.unused += 1;
            // Not all in the same sweep.
            let looks = section.unused > 1 && is_turn(s, section.unused, LOOKS);
            section.unused < KEPT && !(looks && section.is_settled(world, weather, s))
        });
        self.sweeps = self.sweeps.wrapping_add(1);
        let is_in = |(s, section): &(&IVec3, &Section)| !section.is_slow || is_turn(**s, self.sweeps, SLOW);
        let left: Vec<_> = self.sections.iter().filter(is_in).map(|(s, _)| *s).collect();
        self.sweep = Sweep { share: left.len().div_ceil(SPREAD), left, ..Sweep::default() };
        self.known.retain(|s, _| self.sections.contains_key(s));
        self.sweep.gains.extend(sunlit);
        for (&p, &heat) in caught {
            self.sweep.gains.entry(section_of(p)).or_default().push((index(p), heat));
        }
        for (p, temperature) in rooms.iter().flat_map(|r| r.cells.iter().map(|&p| (p, r.temperature))) {
            // That's known already, and until it's done, rooms go by it.
            self.change(p, |_| temperature);
            let near: HashSet<_> = cells(0, 2).map(|c| section_of(p + c * 2 - 1)).collect();
            near.into_iter().for_each(|s| self.sweep.airs.entry(s).or_default().push((p, temperature)));
        }
    }

    /// Do a tick's share of the sweep that's under way.
    pub(super) fn go_on(&mut self, world: &World, weather: &Weather) {
        self.do_some(self.sweep.share, world, weather);
    }

    /// Do all that's left of it. From now on, what it comes to is how warm everything is.
    pub(super) fn finish(&mut self, world: &World, weather: &Weather) {
        self.do_some(self.sweep.left.len(), world, weather);
        for (s, temperatures) in std::mem::take(&mut self.sweep).done {
            self.sections.get_mut(&s).expect("they're only let go of when a sweep starts").temperatures = temperatures;
        }
    }

    fn do_some(&mut self, count: usize, world: &World, weather: &Weather) {
        for s in self.sweep.left.split_off(self.sweep.left.len().saturating_sub(count)) {
            if world.chunk(ChunkPos::new(s.x, s.z)).is_some() {
                let known = self.look(world, s);
                let swept = self.swept(world, weather, s, &known);
                self.known.insert(s, known);
                self.sweep.done.insert(s, swept);
            }
        }
    }

    /// What's known of the blocks in a section, for this sweep. It's looked at anew if any of them changed.
    fn look(&mut self, world: &World, s: IVec3) -> Known {
        let known = self.known.remove(&s).filter(|_| !is_turn(s, self.sweeps, LOOKS_ANYWAY));
        known.filter(|known| known.like == like(world, s)).unwrap_or_else(|| Known::of(world, s))
    }

    /// What the temperatures in a section become.
    fn swept(&self, world: &World, weather: &Weather, s: IVec3, known: &Known) -> Vec<u32> {
        let origin = s * SIZE;
        let mut gains = vec![0.0; CELLS];
        for &(i, heat) in self.sweep.gains.get(&s).into_iter().flatten() {
            gains[i] += heat;
        }
        let mut grid = self.grid(world, weather, s, known);
        for &(p, temperature) in self.sweep.airs.get(&s).into_iter().flatten() {
            let c = off(p, origin);
            if c.cmpge(IVec3::NEG_ONE).all() && c.cmple(IVec3::splat(SIZE)).all() {
                let i = padded(c);
                (grid.mass.to_mut()[i], grid.resistance.to_mut()[i]) = (f32::INFINITY, AIR_RESISTANCE);
                grid.temperature[i] = temperature;
            }
        }
        let is_slow = self.sections.get(&s).is_some_and(|section| section.is_slow);
        let seconds = if is_slow { SLOW as f32 * SWEEP } else { SWEEP };
        // A column at a time, so that the compiler does several cells at once.
        const N: usize = SIZE as usize;
        let mut swept = Vec::with_capacity(CELLS);
        for (x, z) in all_columns() {
            let first = padded(IVec3::new(x, 0, z));
            let column =
                |of: &[f32], from: usize| -> [f32; N] { of[from..from + N].try_into().expect("it's that long") };
            let (resistance, temperature) = (column(&grid.resistance, first), column(&grid.temperature, first));
            let mass = column(&grid.mass, first);
            let mut heat = column(&gains, index(IVec3::new(x, 0, z)));
            let mut all_passes = [0.0; N];
            for step in [1, PADDED as usize, (PADDED * PADDED) as usize] {
                for from in [first - step, first + step] {
                    let (resistance_there, there) = (column(&grid.resistance, from), column(&grid.temperature, from));
                    for i in 0..N {
                        let passes = passes(resistance[i], resistance_there[i]);
                        heat[i] += passes * (there[i] - temperature[i]);
                        all_passes[i] += passes;
                    }
                }
            }
            let warmer = |i: usize| gets_warmer(heat[i], all_passes[i], mass[i], seconds);
            swept.extend((0..N).map(|i| pack(temperature[i] + warmer(i))));
        }
        swept
    }

    /// A section as it is, without rooms.
    fn grid<'a>(&self, world: &World, weather: &Weather, s: IVec3, known: &'a Known) -> Grid<'a> {
        let origin = s * SIZE;
        let outdoors: Vec<_> = (-1..=SIZE).map(|y| weather.outdoors((origin + IVec3::Y * y).as_vec3())).collect();
        // Most are in one of these, so each is only looked up once.
        let beside = |x: i32, z: i32| self.sections.get(&section_of(origin + IVec3::new(x, 0, z)));
        let here = beside(0, 0);
        let (west, east, north, south) = (beside(-1, 0), beside(SIZE, 0), beside(0, -1), beside(0, SIZE));
        let mut temperature = vec![0.0; ALL_PADDED];
        for (c, ys) in touching() {
            let bottom = origin + c;
            let section = match (c.x, c.z) {
                (-1, _) => west,
                (SIZE, _) => east,
                (_, -1) => north,
                (_, SIZE) => south,
                _ => here,
            };
            let (first, first_padded) = (index(bottom), padded(c));
            // Few need it.
            let mut ground: Option<Option<GroundIn>> = None;
            for y in ys {
                let p = bottom + IVec3::Y * y;
                let i = first_padded.wrapping_add_signed(y as isize);
                let outdoors = outdoors[(y + 1) as usize];
                let source = known.source[i];
                temperature[i] = match source {
                    Source::Outdoors => outdoors,
                    Source::Underground => world.air_underground(p).unwrap_or(outdoors),
                    Source::Water => world.unheated(weather, p),
                    Source::Block | Source::Ice => {
                        let stored = match (0..SIZE).contains(&y) {
                            true => section.map(|s| unpack(s.temperatures[first + y as usize])),
                            false => self.at(p),
                        };
                        let mut in_ground =
                            || ground.get_or_insert_with(|| world.ground_in(bottom.x, bottom.z)).as_mut()?.at(p.y);
                        let temperature = stored.or_else(&mut in_ground).unwrap_or(outdoors);
                        if source == Source::Ice { temperature.min(0.0) } else { temperature }
                    }
                };
            }
        }
        Grid { mass: Cow::Borrowed(&known.mass), resistance: Cow::Borrowed(&known.resistance), temperature }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::PlaceSet;

    #[test]
    fn what_is_around_players_and_fires_is_there_at_once_and_the_rest_soon() {
        let mut world = crate::made::world(1, 1);
        world.prepare(8, 8);
        let at = IVec3::new(8, crate::made::GROUND + 2, 8);
        let room = |p: IVec3| Room {
            cells: [p].into_iter().collect(),
            holes: Vec::new(),
            fires: Vec::new(),
            makes_smoke: 0.0,
            heat: 0.0,
            temperature: 0.0,
            smoke: 0.0,
            smoky: PlaceSet::default(),
        };
        let burrows: Vec<_> = (0..4).map(|i| room(at + IVec3::Y * SIZE * i)).collect();
        let weather = Weather::new(1, 0.0);
        let begun = |at_once: &[IVec3], times: usize| {
            let mut blocks = Blocks::default();
            (0..times).for_each(|_| blocks.cover(&world, &burrows, &[], at_once, &weather));
            blocks.sections.len()
        };
        let all = begun(&[], 100);
        assert!(all >= 2 * NEW, "{all}");
        assert_eq!((begun(&[], 1), begun(&[], 2)), (NEW, 2 * NEW));
        let everywhere: Vec<_> = burrows.iter().flat_map(|r| r.cells.iter().copied()).collect();
        assert_eq!(begun(&everywhere, 1), all);
    }

    #[test]
    fn slow_sections_are_in_every_other_sweep() {
        let mut world = crate::made::world(1, 1);
        world.prepare(8, 8);
        let weather = Weather::new(1, 0.0);
        let p = IVec3::new(8, crate::made::GROUND + 2, 8);
        let mut blocks = Blocks::default();
        let mut times = |is_slow: bool| {
            let swept = (0..6).filter(|_| {
                blocks.cover(&world, &[], &[p], &[], &weather);
                blocks.slow_down([p].iter().filter(|_| is_slow), [p].iter().filter(|_| !is_slow));
                blocks.sweep(&world, &mut [], &Places::default(), Vec::new(), &weather);
                let is_in = blocks.sweep.left.contains(&section_of(p));
                blocks.finish(&world, &weather);
                is_in
            });
            swept.count()
        };
        assert_eq!((times(false), times(true)), (6, 3));
    }

    #[test]
    fn nothing_gets_past_what_it_touches_in_a_slow_sweep() {
        let seconds = SLOW as f32 * SWEEP;
        for &block in Block::ALL {
            let Some(m) = material(block) else { continue };
            // More of it on all sides, which is a degree warmer.
            let all = 6.0 * passes(m.resistance(), m.resistance());
            let warmer = gets_warmer(all, all, m.mass, seconds);
            assert!(warmer > 0.0 && warmer <= 1.0 + 1e-6, "{block:?} {warmer}");
            // Those that aren't in it aren't held back.
            let usual = all * SWEEP / m.mass;
            assert!((gets_warmer(all, all, m.mass, SWEEP) - usual).abs() < 1e-6, "{block:?} {usual}");
        }
    }

    #[test]
    fn what_is_beside_water_with_a_block_in_it_touches_water() {
        let mut world = crate::made::world(1, 1);
        world.prepare(8, 8);
        let weather = Weather::new(1, 0.0);
        let p = IVec3::new(8, crate::made::GROUND + 20, 8);
        let touches = |world: &World| {
            let known = Known::of(world, section_of(p));
            let grid = Blocks::default().grid(world, &weather, section_of(p), &known);
            let i = padded(p - section_of(p) * SIZE);
            (grid.mass[i], grid.resistance[i], grid.temperature[i])
        };
        world.set(p, Block::Water);
        let water = touches(&world);
        for block in [Block::Ladder, Block::Slab] {
            world.set_soaked(p, block, None);
            assert_ne!(touches(&world), water, "{block:?}");
            world.wet(p);
            assert_eq!(touches(&world), water, "{block:?}");
        }
    }

    #[test]
    fn blocks_are_only_looked_at_again_once_they_or_the_snow_and_water_around_them_change() {
        let mut world = crate::made::world(1, 2);
        world.prepare(8, 8);
        // Beside the next chunk, which the section touches.
        let s = section_of(IVec3::new(8, crate::made::GROUND + 20, 8));
        let p = s * SIZE + IVec3::new(15, 5, 8);
        // Not a turn at which it's looked at anyway.
        let sweeps = (0..).find(|&sweep| !is_turn(s, sweep, LOOKS_ANYWAY)).unwrap();
        let mut blocks = Blocks { sweeps, ..Blocks::default() };
        let first = Known::of(&world, s);
        blocks.known.insert(s, Known { mass: Vec::new(), ..first.clone() });
        let kept = blocks.look(&world, s);
        assert!(kept.mass.is_empty(), "nothing changed");
        blocks.known.insert(s, kept);
        let turn = (0..).find(|&sweep| is_turn(s, sweep, LOOKS_ANYWAY)).unwrap();
        let sweeps = std::mem::replace(&mut blocks.sweeps, turn);
        assert!(blocks.look(&world, s) == first, "it's looked at anyway in its turn");
        blocks.sweeps = sweeps;
        type Change = (&'static str, fn(&mut World, IVec3));
        let changes: [Change; 9] = [
            ("a block is placed", |world, p| world.set(p, Block::Planks)),
            ("one is placed in the next chunk", |world, p| world.set(p + IVec3::X, Block::Stone)),
            ("one is taken away", |world, p| world.set(p, Block::Air)),
            ("a shrub is snowed in", |world, p| {
                world.set(p - IVec3::Y, Block::Stone);
                world.set(p, Block::Shrub);
                world.bury(p, 4);
            }),
            ("that snow melts", |world, p| world.bury(p, 0)),
            ("a ladder gets into water", |world, p| {
                world.set(p, Block::Ladder);
                world.wet(p);
            }),
            ("the water around it freezes", |world, p| world.freeze(p, Block::Ice)),
            ("that thaws", |world, p| world.freeze(p, Block::Water)),
            ("it drains", |world, p| world.soak(p, None)),
        ];
        let mut known = first;
        for (what, change) in changes {
            change(&mut world, p);
            blocks.known.insert(s, known.clone());
            let now = blocks.look(&world, s);
            assert!(now == Known::of(&world, s), "{what}");
            assert_ne!(now.like, known.like, "{what}");
            known = now;
        }
    }

    #[test]
    fn temperatures_are_stored_as_they_are() {
        for temperature in [-273.0, -100.25, -64.0, -63.5, 0.0, 21.75, 2500.0] {
            assert_eq!(unpack(pack(temperature)), temperature);
        }
        // As in saves.
        assert_eq!((pack(-64.0), pack(0.0)), (0, 64 * 512));
    }
}
