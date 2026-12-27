//! Which graphics card draws the game, and whether there's a faster one that should.

use crate::hud::{LETTER, Painter, SHADE, Screen, WHITE, YELLOW};
use crate::menu::Page;
use wgpu::{Backends, DeviceType};

const ROW: f32 = 13.0;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Graphics {
    /// What the card is called that's used.
    pub card: String,
    pub missed: Option<Missed>,
}

/// A faster card that isn't used.
#[derive(Clone, Debug, PartialEq)]
pub struct Missed {
    pub name: String,
    pub why: &'static str,
}

/// A card that there is, whether or not it can be used.
#[derive(Clone)]
struct Card {
    name: String,
    kind: DeviceType,
    why: &'static str,
}

impl Graphics {
    pub fn of(instance: &wgpu::Instance, adapter: &wgpu::Adapter) -> Self {
        let used = adapter.get_info();
        if !could_be_faster(used.device_type) {
            return Self { card: used.name, missed: None };
        }
        let listed = pollster::block_on(instance.enumerate_adapters(Backends::all()));
        let listed = listed.iter().map(|adapter| {
            let info = adapter.get_info();
            Card { name: info.name, kind: info.device_type, why: "It can't draw to this window." }
        });
        let missed = faster(used.device_type, listed.chain(plugged_in()));
        Self { card: used.name, missed }
    }

    /// Tell of a faster card at the bottom of the main menu, where the game starts.
    pub fn paint(&self, ui: &mut Painter, screen: &Screen) {
        let Screen::Menu(menu) = screen else { return };
        if !matches!(menu.page(), Page::Main) {
            return;
        }
        let lines = self.warning();
        let fit = (ui.size.x / LETTER) as usize - 3;
        let widest = lines.iter().map(|line| line.chars().count().min(fit)).max().unwrap_or(0) as f32 * LETTER;
        let height = lines.len() as f32 * ROW;
        let (left, top) = (((ui.size.x - widest) / 2.0).round(), ui.size.y - height - 6.0);
        if !lines.is_empty() {
            ui.rect(left - 6.0, top - 4.0, widest + 12.0, height + 4.0, SHADE);
        }
        for (row, line) in lines.iter().enumerate() {
            let line: String = line.chars().take(fit).collect();
            ui.text(left, top + row as f32 * ROW, &line, if row == 0 { YELLOW } else { WHITE });
        }
    }

    fn warning(&self) -> Vec<String> {
        self.missed.as_ref().map_or_else(Vec::new, |missed| {
            vec![
                "The game isn't using your fast graphics card".into(),
                format!("Using: {}", self.card),
                format!("Should be: {}", missed.name),
                missed.why.into(),
            ]
        })
    }
}

/// How fast a card of this kind is, compared to others.
fn speed(kind: DeviceType) -> u8 {
    match kind {
        DeviceType::DiscreteGpu => 2,
        DeviceType::Cpu => 0,
        _ => 1,
    }
}

/// Not if it isn't known what kind it is: with OpenGL, that can be the fast one.
fn could_be_faster(used: DeviceType) -> bool {
    matches!(used, DeviceType::IntegratedGpu | DeviceType::Cpu)
}

/// The fastest of these cards, if it's faster than the kind that's used. Of those as fast, it's the first.
fn faster(used: DeviceType, cards: impl Iterator<Item = Card>) -> Option<Missed> {
    let fastest = cards.min_by_key(|card| std::cmp::Reverse(speed(card.kind)))?;
    let is_faster = could_be_faster(used) && speed(fastest.kind) > speed(used);
    is_faster.then_some(Missed { name: fastest.name, why: fastest.why })
}

/// The cards in the computer, also those without a driver that works, which nothing else tells of. Windows lists those
/// itself, and Macs have none.
#[cfg(not(target_os = "linux"))]
fn plugged_in() -> Vec<Card> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn plugged_in() -> Vec<Card> {
    use std::fs::read_to_string;
    let Ok(devices) = std::fs::read_dir("/sys/bus/pci/devices") else { return Vec::new() };
    let ids = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids"]
        .iter()
        .find_map(|path| std::fs::read(path).ok())
        .unwrap_or_default();
    let ids = String::from_utf8_lossy(&ids);
    devices
        .flatten()
        .filter_map(|device| {
            let read =
                |file| Some(read_to_string(device.path().join(file)).ok()?.trim().trim_start_matches("0x").into());
            let (class, vendor, id): (String, String, String) = (read("class")?, read("vendor")?, read("device")?);
            // Displays.
            if class.starts_with("03") { card(&ids, &vendor, &id) } else { None }
        })
        .collect()
}

/// By the numbers of who made it and what it is. `ids` is what those are called.
#[cfg(any(target_os = "linux", test))]
fn card(ids: &str, vendor: &str, id: &str) -> Option<Card> {
    // Of the others, it isn't known if they're fast. They share a driver with the slow ones, so they're rarely missed.
    let (maker, kind) = match vendor {
        "10de" => ("NVIDIA", DeviceType::DiscreteGpu),
        "1002" => ("AMD", DeviceType::IntegratedGpu),
        "8086" => ("Intel", DeviceType::IntegratedGpu),
        _ => return None,
    };
    let model = ids
        .lines()
        .skip_while(|line| !line.starts_with(vendor))
        .skip(1)
        .take_while(|line| line.starts_with(['\t', '#']))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(id))
        .map_or("graphics card", str::trim);
    // The chip, and then what it's sold as.
    let model = model.split_once('[').map_or(model, |(_, sold_as)| sold_as.trim_end_matches(']'));
    Some(Card { name: format!("{maker} {model}"), kind, why: "Its driver is missing or doesn't work." })
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: &str = "# List
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t25ac  Another
10de  NVIDIA Corporation
\t0020  NV4 [Riva TNT]
\t\t1043 25ac  Of someone else
\t25ac  GA107BM / GN20-P0-R-K2 [GeForce RTX 3050 6GB Laptop GPU]
8086  Intel Corporation
\ta7a0  Raptor Lake-P [Iris Xe Graphics]
";

    fn missed(used: DeviceType, there: &[(&str, DeviceType)]) -> Option<String> {
        let cards = there.iter().map(|&(name, kind)| Card { name: name.into(), kind, why: "" });
        faster(used, cards).map(|missed| missed.name)
    }

    #[test]
    fn it_tells_only_of_a_faster_card() {
        use DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other};
        let both = [("Iris", IntegratedGpu), ("RTX", DiscreteGpu), ("RTX without a driver", DiscreteGpu)];
        assert_eq!(missed(IntegratedGpu, &both), Some("RTX".into()));
        assert_eq!(missed(DiscreteGpu, &both), None);
        assert_eq!(missed(IntegratedGpu, &both[..1]), None);
        assert_eq!(missed(Cpu, &both[..1]), Some("Iris".into()));
        assert_eq!(missed(Cpu, &[("llvmpipe", Cpu)]), None);
        assert_eq!(missed(Other, &both), None, "that may be the fast one");
        assert_eq!(missed(IntegratedGpu, &[]), None);
    }

    #[test]
    fn cards_without_a_driver_have_names() {
        let named = |ids, vendor, id| card(ids, vendor, id).map(|card| card.name);
        assert_eq!(named(IDS, "10de", "25ac"), Some("NVIDIA GeForce RTX 3050 6GB Laptop GPU".into()));
        assert_eq!(named(IDS, "8086", "a7a0"), Some("Intel Iris Xe Graphics".into()));
        assert_eq!(named(IDS, "10de", "ffff"), Some("NVIDIA graphics card".into()));
        assert_eq!(named("", "10de", "25ac"), Some("NVIDIA graphics card".into()));
        assert_eq!(named(IDS, "1af4", "1050"), None, "it's a virtual machine's");
    }
}
