//! Which wild animals get stuck in a real world, how they got there, whether they get out, and what they die of. It only
//! reports, and takes a while:
//! `X=600 Z=-900 FROM=1.4 DAYS=1 cargo test -p taiga-sim report_stuck_animals -- --ignored --nocapture`.

use crate::animals::{Animal, Kind};
use crate::hash::HashMap;
use crate::regions::Regions;
use crate::{DAY, Input, Point, Sim, TICK_RATE};
use std::collections::BTreeMap;

/// One with fewer spots in reach than this is shut in, and how often that's looked at, in seconds.
const FEW: usize = 60;
const LOOKS: u32 = 5;
/// For how many seconds one that flies or swims has to stay within so many blocks to be told of.
const LONG: u32 = 120;
const NEAR: f32 = 1.5;

struct Known {
    kind: Kind,
    pos: Point,
    food: f32,
    /// How long it's been in view, and whether it has ever had room.
    seen: u32,
    had_room: bool,
    shut: Option<Shut>,
    stayed: (Point, u32),
}

/// A time that it was shut in.
#[derive(Clone)]
struct Shut {
    since: u32,
    how: String,
    room: usize,
    food: f32,
    meals: u32,
    at: Point,
}

fn died_of(sim: &Sim, a: &Animal) -> &'static str {
    match a {
        _ if a.eaten => "eaten",
        _ if a.food <= 0.0 => "starved",
        _ if a.life.is_over(a.kind) => "of age",
        _ if sim.feels(a.middle()) < a.kind.species().stands => "froze",
        _ if a.since_hit < 30.0 => "killed",
        _ => "?",
    }
}

fn state(sim: &Sim, a: &Animal) -> String {
    let p = a.pos.raw();
    let at = a.middle().floor().as_ivec3();
    let top = sim.world.top(at.x, at.z).unwrap_or(0);
    let on = sim.world.at((a.pos + glam::Vec3::NEG_Y * 0.1).floor().as_ivec3());
    format!(
        "at {:.1} {:.1} {:.1} (top {top}) on {on:?} food {:.2} health {:.0} fear {:.1} asleep {} blocked {} finds nothing {} bound {} foe {} hunts at {} dug {} burrow {} v {:.1}",
        p.x,
        p.y,
        p.z,
        a.food,
        a.health,
        a.fear,
        a.asleep,
        a.blocked,
        a.finds_nothing,
        a.bound.is_some(),
        a.foe.is_some(),
        a.hunts_at.is_some(),
        a.dug_at.is_some(),
        a.home.is_some(),
        a.velocity.length(),
    )
}

#[test]
#[ignore = "it's a report"]
fn report_stuck_animals() {
    let env = |name: &str, or: f64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let mut sim = Sim::new(env("SEED", 1.0) as u32, env("RADIUS", 10.0) as i32);
    if env("FROM", 0.0) > 0.0 {
        sim.time = env("FROM", 0.0) * DAY;
        sim = Sim::load(&sim.save(), env("RADIUS", 10.0) as i32).unwrap();
    }
    sim.goes_on = true;
    (sim.player.pos.x, sim.player.pos.z) = ((env("X", 0.0) as f32).into(), (env("Z", 0.0) as f32).into());
    sim.populations.set(Regions::new(&sim.world.land), &sim.world.chunks);
    sim.settle_dragons();
    let lairs: Vec<_> = sim.world.land.lairs().iter().filter(|l| l.is_first()).copied().collect();
    if let Some(lair) = lairs.get(env("LAIR", 1e6) as usize) {
        let at = lair.middle();
        println!("lair at {:?}, of {}", at.raw(), lairs.len());
        (sim.player.pos.x, sim.player.pos.z) = (at.x + env("OFF", 0.0) as f32, at.z);
    }
    if env("CAVE", 0.0) > 0.0 {
        let regions = sim.populations.regions().unwrap();
        let here = crate::ChunkPos::of_block(env("X", 0.0) as i32, env("Z", 0.0) as i32);
        let beetles = crate::regions::real::number(Kind::Beetle).unwrap();
        let mut caves = here.within(120);
        caves.retain(|pos| regions.would_be_in(beetles, std::iter::once(*pos)) > 1.0);
        let pos = caves[env("CAVE", 1.0) as usize % caves.len()];
        println!("a cave in chunk {pos:?}, of {}", caves.len());
        (sim.player.pos.x, sim.player.pos.z) = (((pos.x * 16) as f32).into(), ((pos.z * 16) as f32).into());
    }
    for _ in 0..3 {
        sim.stream();
        while !sim.world.is_settled() {
            sim.stream();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    sim.player.pos = sim.world.place_to_stand(sim.player.pos).unwrap_or(sim.player.pos);
    // Out of everyone's way.
    sim.player.pos.y += env("UP", 0.0) as f32;
    let up = sim.player.pos;
    let mut known: HashMap<u32, Known> = HashMap::default();
    let seconds = (env("DAYS", 1.0) * DAY) as u32;
    // In seconds: of each kind, all, shut in, and shut in awake and hungry.
    let mut spent: BTreeMap<&str, [u64; 3]> = BTreeMap::new();
    let mut ends: BTreeMap<(&str, String), u32> = BTreeMap::new();
    let mut stays = 0;
    let mut traced: Vec<u32> = Vec::new();
    let mut died: BTreeMap<(&str, &str), u32> = BTreeMap::new();
    let mut nothing: BTreeMap<&str, u64> = BTreeMap::new();
    for second in 0..seconds {
        for tick in 0..TICK_RATE as u32 {
            for a in sim.animals.all.iter().filter(|a| tick < 24 && traced.contains(&a.tag())) {
                let (p, m) = (a.pos.raw(), a.middle());
                let cell = m.floor().as_ivec3();
                println!(
                    "      #{} pos {:.3} {:.3} {:.3} v {:.2?} middle {:.3} cell {:?} fill {:.2} in water {} heading {:.2} until turn {:.2} swims {:?} scared {}",
                    a.tag(),
                    p.x,
                    p.y,
                    p.z,
                    a.velocity.to_array(),
                    m.y,
                    sim.world.at(cell),
                    sim.world.fill(cell),
                    sim.world.is_in_water(m),
                    a.heading,
                    a.until_turn,
                    matches!(a.goes_on, Some(crate::animals::GoesOn::Swims(_))),
                    a.fear > 0.0,
                );
            }
            sim.vitals = Default::default();
            sim.death = None;
            if env("UP", 0.0) > 0.0 {
                (sim.player.pos, sim.player.velocity) = (up, glam::Vec3::ZERO);
            }
            sim.tick(&Input::default());
        }
        traced.clear();
        let mut now: HashMap<u32, Known> = HashMap::default();
        let animals = &sim.animals.all;
        let mut end = |k: &Known, shut: &Shut, how: &str| {
            let s = second - shut.since;
            println!(
                "SHUT {} for {s} s, day {:.2}: {}; {how}; room {} food {:.2} -> {:.2}, {} meals, at {:.0?}",
                k.kind.name(),
                sim.time / DAY,
                shut.how,
                shut.room,
                shut.food,
                k.food,
                shut.meals,
                shut.at.raw().to_array()
            );
            let short = if s < 60 { "under a minute" } else { "a minute or more" };
            *ends.entry((k.kind.name(), format!("{short}: {how}"))).or_default() += 1;
        };
        for a in animals.iter().filter(|a| !a.life.tame) {
            let before = known.remove(&a.tag());
            if a.is_dead() {
                if let Some(k) = &before {
                    let (of, last) = (died_of(&sim, a), k.pos.y - a.pos.y);
                    if of == "?" || of == "froze" {
                        let (feels, stands) = (sim.feels(a.middle()), a.kind.species().stands);
                        println!(
                            "DIED {} {of}, day {:.2}: was {last:.1} higher, feels {feels:.0} stands {stands:.0}, since hit {:.0}, food before {:.2}, {}",
                            a.kind.name(),
                            sim.time / DAY,
                            a.since_hit,
                            k.food,
                            state(&sim, a)
                        );
                    }
                    *died.entry((a.kind.name(), died_of(&sim, a))).or_default() += 1;
                }
                if let Some(k) = before
                    && let Some(shut) = &k.shut
                {
                    end(&k, shut, &format!("died: {}", died_of(&sim, a)));
                }
                continue;
            }
            let mut k = before.unwrap_or(Known {
                kind: a.kind,
                pos: a.pos,
                food: a.food,
                seen: 0,
                had_room: false,
                shut: None,
                stayed: (a.pos, 0),
            });
            let s = spent.entry(a.kind.name()).or_default();
            s[0] += 1;
            *nothing.entry(a.kind.name()).or_default() += u64::from(a.finds_nothing && !a.asleep);
            let rests = a.asleep || a.hibernating;
            let had = k.stayed;
            k.stayed =
                if k.stayed.0.distance(a.pos) < NEAR && !rests { (k.stayed.0, k.stayed.1 + 1) } else { (a.pos, 0) };
            if a.kind.swims() && had.1 >= LONG && k.stayed.1 == 0 {
                println!("STAYED {} #{} for {} s, then {}", a.kind.name(), a.tag(), had.1, state(&sim, a));
            }
            let crawls = matches!(a.kind, Kind::CaveSpider | Kind::Squirrel | Kind::Beaver);
            let walks =
                !a.kind.flies() && !a.kind.swims() && !crawls && a.kind != Kind::IceDragon && a.kind != Kind::Bat;
            let is_home = a.lair.is_some_and(|l| a.is_at(l.middle()));
            if !walks && !crawls && !a.kind.flies() && a.kind != Kind::Bat && !is_home && k.stayed.1 == LONG {
                stays += 1;
                if a.kind.swims() {
                    traced.push(a.tag());
                }
                println!("STAYS {} #{}, day {:.2}: {}", a.kind.name(), a.tag(), sim.time / DAY, state(&sim, a));
                let p = a.middle().floor().as_ivec3();
                println!(
                    "    current {:.2?} here, velocity {:.2?}, heading {:.2}, shuts {:?}",
                    sim.world.current(a.middle()).to_array(),
                    a.velocity.to_array(),
                    a.heading,
                    a.goes_on.is_some()
                );
                for y in (-2..=1).rev() {
                    for z in -1..=1 {
                        let cell = |x| {
                            format!(
                                "{:>14}",
                                sim.world.at(p + glam::IVec3::new(x, y, z)).map_or("-".into(), |b| format!("{b:?}"))
                            )
                        };
                        println!("    y{y:+} {}", (-2..=2).map(cell).collect::<String>());
                    }
                }
            }
            if a.kind == Kind::IceDragon && second % 30 == 0 && !is_home {
                println!("DRAGON #{} {second} s, {} s here: {}", a.tag(), k.stayed.1, state(&sim, a));
            }
            if walks && a.airborne <= 0.0 && !rests && (second + a.tag()) % LOOKS == 0 {
                let room = a.room(&sim.world, FEW).unwrap_or(FEW);
                if room < FEW && k.shut.is_none() {
                    let fell = k.pos.y - a.pos.y;
                    let how = match k.had_room {
                        true => format!("got there itself, {fell:.1} down in {LOOKS} s"),
                        false if k.seen < 2 * LOOKS => "turned up there".into(),
                        false => "was resting".into(),
                    };
                    k.shut = Some(Shut {
                        since: second,
                        how: format!("{how}, {}", state(&sim, a)),
                        room,
                        food: a.food,
                        meals: 0,
                        at: a.pos,
                    });
                } else if room >= FEW {
                    k.had_room = true;
                    if let Some(shut) = k.shut.take() {
                        k.food = a.food;
                        let up = a.pos.y - shut.at.y;
                        let dug = a.dug_at.is_some_and(|at| sim.ticks.wrapping_sub(at) < 600);
                        end(
                            &k,
                            &shut,
                            &format!(
                                "got out, {}{}",
                                if up > 0.5 {
                                    "up"
                                } else if up < -0.5 {
                                    "down"
                                } else {
                                    "level"
                                },
                                if dug { ", digging" } else { "" }
                            ),
                        );
                    }
                }
                k.pos = a.pos;
            }
            if let Some(shut) = &mut k.shut {
                s[1] += 1;
                s[2] += u64::from(a.food < 0.25 && !rests);
                shut.meals += u32::from(a.food > k.food + 0.01);
            }
            (k.food, k.seen) = (a.food, k.seen + 1);
            now.insert(a.tag(), k);
        }
        for k in known.values().filter(|k| k.shut.is_some()) {
            end(k, k.shut.as_ref().unwrap(), "left");
        }
        known = now;
        if second + 1 == seconds {
            for k in known.values().filter(|k| k.shut.is_some()) {
                end(k, k.shut.as_ref().unwrap(), "still there");
            }
        }
        if second % 240 == 0 {
            eprintln!("{second} s of {seconds}, {} animals", known.len());
        }
    }
    println!("{:16} {:>8} {:>8} {:>8}", "", "about", "shut %", "+hungry %");
    for (kind, [all, shut, hungry]) in &spent {
        let part = |n: u64| 100.0 * n as f64 / *all as f64;
        println!("{kind:16} {:>8.1} {:>8.2} {:>8.2}", *all as f64 / f64::from(seconds), part(*shut), part(*hungry));
    }
    ends.iter().for_each(|((kind, how), n)| println!("{kind}: {n} x {how}"));
    died.iter().for_each(|((kind, of), n)| println!("{kind}: {n} died: {of}"));
    for (kind, n) in nothing.iter().filter(|n| *n.1 > 0) {
        println!("{kind}: finds nothing to eat {:.1}% of the time", 100.0 * *n as f64 / spent[kind][0] as f64);
    }
    for a in sim.animals.living().filter(|a| matches!(a.kind, Kind::Beetle | Kind::Salamander)) {
        let cell = a.middle().floor().as_ivec3();
        let (dark, room) = (sim.world.is_in_a_hole(cell), a.room(&sim.world, 2000));
        println!("{} dark {dark} room {room:?}: {}", a.kind.name(), state(&sim, a));
    }
    println!("{stays} stayed put in the air or water");
}

/// How a dragon that's under a roof of rock gets away, next to one over it: how many blocks it gets from there in 30 seconds.
/// `LAIR=0 cargo test -p taiga-sim report_dragons_under_roofs -- --ignored --nocapture`.
#[test]
#[ignore = "it's a report"]
fn report_dragons_under_roofs() {
    use glam::{IVec3, Vec3};
    let env = |name: &str, or: f64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let mut sim = Sim::new(1, 10);
    (sim.time, sim.goes_on, sim.animals.spawning) = (0.4 * DAY, true, false);
    let lairs: Vec<_> = sim.world.land.lairs().iter().filter(|l| l.is_first()).copied().collect();
    let at = lairs[env("LAIR", 0.0) as usize].middle();
    (sim.player.pos.x, sim.player.pos.z) = (at.x, at.z);
    for _ in 0..3 {
        sim.stream();
        while !sim.world.is_settled() {
            sim.stream();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    sim.player.pos = sim.world.place_to_stand(sim.player.pos).unwrap() + Vec3::Y * 80.0;
    let up = sim.player.pos;
    let life = crate::young::Life::aged(env("AGE", 60.0) as f32);
    let new = |pos: Point| {
        let mut a = Animal::at(Kind::IceDragon, pos);
        (a.life, a.food) = (life, 0.3);
        a.health = life.health(Kind::IceDragon);
        a.lair = Some(lairs[env("LAIR", 0.0) as usize]);
        a
    };
    let middle = up.floor().as_ivec3();
    let mut spots = Vec::new();
    for (x, z) in (-90..=90).step_by(2).flat_map(|x| (-90..=90).step_by(2).map(move |z| (x, z))) {
        let (x, z) = (middle.x + x, middle.z + z);
        let Some(top) = sim.world.top(x, z) else { continue };
        for y in (top - 60).max(1)..top - 6 {
            let p = IVec3::new(x, y, z);
            let is = |p: IVec3| sim.world.at(p).is_some_and(|b| b.is_solid());
            if !is(p) && is(p - IVec3::Y) && !sim.world.is_in_a_hole(p) {
                let a = new(Point::from(p.as_vec3() + Vec3::new(0.5, 0.05, 0.5)));
                // The way out is near.
                let is_open = (1..12).any(|d| {
                    let q = p + IVec3::X * d;
                    let r = p - IVec3::X * d;
                    [q, r].iter().any(|q| sim.world.top(q.x, q.z).is_some_and(|t| t < y))
                });
                if is_open && a.body().touched(&sim.world).is_empty() {
                    spots.push((p, top));
                }
            }
        }
    }
    println!("{} places under a roof with room for one of size {:.1}", spots.len(), life.size(Kind::IceDragon));
    let every = (spots.len() / 16).max(1);
    let mut tried = [0; 2];
    let mut left = [0; 2];
    for (p, top) in spots.iter().step_by(every) {
        for (i, y) in [p.y, top + 1].into_iter().enumerate() {
            let from = Point::from(p.with_y(y).as_vec3() + Vec3::new(0.5, 0.05, 0.5));
            sim.animals.all = vec![new(from)];
            let mut far = 0.0f32;
            for _ in 0..30 * TICK_RATE as u32 {
                (sim.vitals, sim.death, sim.player.pos, sim.player.velocity) =
                    (Default::default(), None, up, Vec3::ZERO);
                sim.tick(&Input::default());
                let Some(a) = sim.animals.all.iter().find(|a| a.kind == Kind::IceDragon) else { break };
                far = far.max(a.pos.distance(from));
            }
            tried[i] += 1;
            left[i] += u32::from(far > 30.0);
            let end = sim.animals.all.iter().find(|a| a.kind == Kind::IceDragon);
            if i == 0 {
                println!(
                    "roof {} over: got {far:.0} away; {}",
                    top - p.y,
                    end.map_or("gone".into(), |a| state(&sim, a))
                );
            }
        }
    }
    println!("under a roof {} of {} got away, over it {} of {}", left[0], tried[0], left[1], tried[1]);
}

/// What frost walkers do in the worst cold, with a fire, for ten minutes.
#[test]
#[ignore = "it's a report"]
fn report_frost_walkers() {
    use glam::IVec3;
    let env = |name: &str, or: f64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let mut sim = Sim::new(1, 8);
    (sim.player.pos.x, sim.player.pos.z) = ((env("X", 0.0) as f32).into(), (env("Z", 0.0) as f32).into());
    let at = sim.player.pos;
    let cold = |t: f64| crate::Weather::new(1, t).outdoors(at);
    // The start of the longest time in some years that it's cold enough.
    let step = DAY / 48.0;
    let (mut run, mut best) = (0, (0, 0.0));
    for i in 0..48 * 24 * 4 {
        run = if cold(f64::from(i) * step) < -42.0 { run + 1 } else { 0 };
        best = if run > best.0 { (run, f64::from(i - run + 1) * step) } else { best };
    }
    println!("{:.2} days under -42, from day {:.2}", f64::from(best.0) / 48.0, best.1 / DAY);
    sim.time = best.1;
    let mut sim = Sim::load(&sim.save(), 8).unwrap();
    sim.goes_on = true;
    sim.animals.spawning = false;
    for _ in 0..3 {
        sim.stream();
        while !sim.world.is_settled() {
            sim.stream();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let c = sim.player.pos.floor().as_ivec3();
    let ground = crate::paths::center(c.with_y(sim.world.top(c.x, c.z).unwrap() + 1));
    let up = ground + glam::Vec3::Y * 20.0;
    let fire = ground.floor().as_ivec3();
    let mut known: HashMap<u32, (Point, u32, u32)> = HashMap::default();
    for second in 0..env("SECONDS", 600.0) as u32 {
        if second % 20 == 0 {
            sim.world.set(fire, crate::Block::Campfire);
            sim.world.set(fire + IVec3::Y, crate::Block::Air);
        }
        // More of them than would come by themselves.
        if second < 60 {
            sim.raise_walkers();
        }
        for _ in 0..TICK_RATE as u32 {
            (sim.vitals, sim.death, sim.player.pos, sim.player.velocity) =
                (Default::default(), None, up, glam::Vec3::ZERO);
            sim.tick(&Input::default());
        }
        for w in sim.animals.all.iter().filter(|a| a.kind == Kind::FrostWalker) {
            let k = known.entry(w.tag()).or_insert((w.pos, 0, second));
            *k = if k.0.distance(w.pos) < NEAR { (k.0, k.1 + 1, k.2) } else { (w.pos, 0, k.2) };
            if second % 60 == 0 {
                let far = w.pos.distance(ground);
                println!(
                    "{second} s #{} came {} still {} s, {far:.0} from the fire, formed {:.2}, room {:?}, {}",
                    w.tag(),
                    k.2,
                    k.1,
                    w.formed(),
                    w.room(&sim.world, 500),
                    state(&sim, w)
                );
            }
        }
    }
    println!("{} in all, {:.0} C", known.len(), sim.weather().outdoors(up));
}
