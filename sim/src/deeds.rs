//! What players do with their hands other than hitting: dig, use what they look at or hold, eat, and pull out a fishing line.
//! A player's own computer finds out when each of that is done, and shows it at once. It tells the server, which does the
//! same if that can be, and tells everyone.

use crate::hands::Target;
use crate::players::Motion;
use crate::{ChunkPos, Input, Sim, TICK};
use glam::IVec3;
use serde::{Deserialize, Serialize};

/// How far from where the server has them a client can say that its player uses something, in blocks: some more than they
/// reach, as it's a bit ahead.
const TOLD_REACH: f32 = 12.0;

/// Something that a player did with their hands in a step, with what they held and which way they looked.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Use {
    pub(crate) deed: Deed,
    /// The slot in hand: they may have changed it since.
    slot: usize,
    yaw: f32,
    pitch: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) enum Deed {
    /// Use what's looked at, or in hand. `pressed` is whether the button was only just pressed, rather than held.
    Click {
        target: Option<Target>,
        pressed: bool,
    },
    /// Be through with digging what's in a cell, or a layer of the snow there.
    Dig(IVec3),
    /// Take rocks or sticks off the ground with the button that digs.
    PickUp(IVec3),
    /// Be through with a mouthful.
    Swallow {
        off_hand: bool,
    },
    PullLine,
}

/// The same, as a client told of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct ToldUse {
    pub used: Use,
    pub from: Motion,
    /// How many ticks ago what they saw was.
    pub ago: u32,
    /// For how many seconds they can have dug until then, and how many passed since they last clicked.
    pub dug: f32,
    pub since: f32,
}

/// Who finds out what a player's hands do.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) enum Finds {
    /// It's all done right here.
    #[default]
    Here,
    /// Their client does, and says so.
    Client,
    /// This is the client.
    ForServer,
}

impl Use {
    /// The chunks that it may change something in: beds and engines are two blocks long.
    pub(crate) fn chunks(&self) -> impl Iterator<Item = ChunkPos> + use<> {
        let at = match self.deed {
            Deed::Click { target, .. } => target.map(|t| t.pos),
            Deed::Dig(pos) | Deed::PickUp(pos) => Some(pos),
            Deed::Swallow { .. } | Deed::PullLine => None,
        };
        let corners = [(-2, -2), (-2, 2), (2, -2), (2, 2)];
        at.into_iter().flat_map(move |p| corners.map(|(x, z)| ChunkPos::of_block(p.x + x, p.z + z)))
    }

    fn cells(&self) -> impl Iterator<Item = IVec3> + use<> {
        let cells = match self.deed {
            Deed::Click { target, .. } => [target.map(|t| t.pos), target.map(|t| t.front)],
            Deed::Dig(pos) | Deed::PickUp(pos) => [Some(pos), None],
            Deed::Swallow { .. } | Deed::PullLine => [None; 2],
        };
        cells.into_iter().flatten()
    }
}

impl Sim {
    /// The player does this now, as they stand and look.
    pub(crate) fn as_use(&self, deed: Deed) -> Use {
        Use { deed, slot: self.inventory.selected(), yaw: self.player.yaw, pitch: self.player.pitch }
    }

    /// Do that from there, as someone who saw the world as it was so many ticks `ago`. Returns whether a client does all of
    /// it ahead of the server.
    pub(crate) fn do_use(&mut self, used: &Use, from: Motion, ago: u32) -> bool {
        let now = self.inventory.selected();
        self.inventory.select(used.slot);
        let foreseen = self.standing(from, (used.yaw, used.pitch), |sim| sim.do_deed(used.deed, ago));
        self.inventory.select(now);
        foreseen
    }

    /// For a client: where this puts up a sign, if it does.
    pub(crate) fn sign_put_up(&mut self, used: &Use, from: Motion) -> Option<IVec3> {
        let Deed::Click { target, pressed } = used.deed else { return None };
        self.standing(from, (used.yaw, used.pitch), |sim| sim.sign_to_place(target, pressed))
    }

    /// What the player's client says that they did, as far as that can be.
    pub(crate) fn do_told_uses(&mut self) {
        for told in std::mem::take(&mut self.uses) {
            let ToldUse { used, from, ago, .. } = told;
            let is_far = |p: IVec3| self.player.pos.distance(p.as_vec3()) > TOLD_REACH;
            let is_right = (used.yaw + used.pitch).is_finite() && from.is_near(self.player.pos);
            if !is_right || used.cells().any(is_far) || !self.had_time_for(&told) {
                continue;
            }
            let heard = self.noises.len();
            if self.do_use(&used, from, ago) {
                self.are_foretold(heard);
            }
            if let Deed::Click { pressed, .. } = used.deed {
                // Whoever presses it again and again doesn't have to wait, but has to let go of it in between.
                self.hands.owes.clicked(if pressed { 2.0 * TICK } else { self.hands.until_next_use });
            }
        }
    }

    /// The player's client makes the noises since there were this many of them by itself.
    pub(crate) fn are_foretold(&mut self, since: usize) {
        self.noises[since..].iter_mut().for_each(|noise| noise.foretold = Some(self.id));
    }

    /// Whether they took as long as it takes. For mouthfuls, `hear_deeds` sees to that.
    fn had_time_for(&mut self, told: &ToldUse) -> bool {
        let ToldUse { used, dug, since, .. } = *told;
        match used.deed {
            Deed::Dig(pos) if self.is_only_dug_there(pos) => false,
            Deed::Dig(pos) => {
                let now = self.inventory.selected();
                self.inventory.select(used.slot);
                let time = self.time_to_dig(pos);
                self.inventory.select(now);
                time.is_some_and(|time| self.hands.owes.dig(time, dug))
            }
            Deed::Click { .. } => self.hands.owes.can_click(since),
            Deed::PickUp(_) | Deed::Swallow { .. } | Deed::PullLine => true,
        }
    }

    /// The button that uses things is down, or not. What goes on for as long as it's held is over if it isn't. Returns whether
    /// it was only just pressed.
    pub(crate) fn hold(&mut self, input: &Input) -> bool {
        let hands = &mut self.hands;
        let pressed = input.use_held && !hands.use_held;
        hands.use_held = input.use_held;
        let goes_on = input.use_held && !pressed;
        hands.let_go_unless(goes_on);
        hands.is_taken &= goes_on;
        pressed
    }
}
