//! Signals between blocks: pressure plates, wires, delays and gates, past
//! the links levers and buttons have (see `usable`).
//!
//! A block's [`Signal`] says what part of a circuit it is. A lever or a
//! button that is on, and a pressure plate something stands on, give a
//! signal. A wire carries it to every wire it touches, and on to what
//! those touch. A gate and a delay take the signals into them from every
//! side but their front and send theirs out of the front, the way whoever
//! put them down looked: a gate at once, as its kind says, and a delay a
//! while after what comes in to it changed. A link carries a signal too,
//! from any part that gives one to the block it is linked to.
//!
//! A door, a trap door, a gate in a fence and a block of boxes with a
//! motion that a wire touches, a gate or a delay points into, or a plate,
//! a wire, a gate or a delay is linked to, opens while a signal reaches
//! it and shuts when none does. One that only levers and buttons are
//! linked to is driven by them as it always was.
//!
//! What a circuit does is worked out from the places that changed: each
//! part joined to them by touching or by links, at most [`MOST_PARTS`],
//! worked out again until it rests.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::{
    BlockFaces, BlockMap,
    block::BlockShape,
    chunk::{AIR, BlockId},
    shape::{BlockFacing, BlockState, UseKind},
    usable::{Links, StateChange, set_moved, use_kind},
};

/// The most parts of a circuit worked out at once.
pub const MOST_PARTS: usize = 4096;

/// How many times a circuit is worked out at most before it is left as it
/// is: gates looping into themselves with no delay never rest.
const MOST_ROUNDS: usize = 64;

/// What part of a circuit a block is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// None: a block a signal does not pass.
    #[default]
    None,
    /// On while something stands on it.
    Plate,
    /// Carries a signal to every wire and part it touches.
    Wire,
    /// Sends on what comes in to it a while after it changed: its press
    /// time, in seconds.
    Delay,
    /// On while every signal into it is.
    And,
    /// On while any signal into it is.
    Or,
    /// On while no signal into it is.
    Not,
    /// On while an odd number of the signals into it are.
    Xor,
}

impl Signal {
    pub const ALL: [Signal; 8] =
        [Signal::None, Signal::Plate, Signal::Wire, Signal::Delay, Signal::And, Signal::Or, Signal::Not, Signal::Xor];

    pub fn name(self) -> &'static str {
        match self {
            Signal::None => "None",
            Signal::Plate => "Pressure Plate",
            Signal::Wire => "Wire",
            Signal::Delay => "Delay",
            Signal::And => "And Gate",
            Signal::Or => "Or Gate",
            Signal::Not => "Not Gate",
            Signal::Xor => "Xor Gate",
        }
    }

    pub fn is_none(&self) -> bool {
        *self == Signal::None
    }

    /// Whether it takes signals in at its back and sides and sends its own
    /// out of its front.
    pub fn points(self) -> bool {
        matches!(self, Signal::Delay | Signal::And | Signal::Or | Signal::Not | Signal::Xor)
    }

    /// What a gate of this kind gives for `on` of its `count` signals in.
    pub fn gives(self, on: usize, count: usize) -> bool {
        match self {
            Signal::And => count > 0 && on == count,
            Signal::Or => on > 0,
            Signal::Not => on == 0,
            Signal::Xor => on % 2 == 1,
            _ => false,
        }
    }
}

/// A delay waiting to change: where it is, when by its world's clock, and
/// whether it turns on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waiting {
    pub at: [i32; 3],
    pub until: f64,
    pub on: bool,
}

/// What working a circuit out asks for: the blocks that change state, and
/// each delay that is to change, after how many seconds and to on or off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settled {
    pub changes: Vec<StateChange>,
    pub waits: Vec<([i32; 3], f32, bool)>,
}

/// What a block is to a circuit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// A lever or a button: on as its state says.
    Switch,
    Part(Signal),
    /// A block a signal opens and shuts.
    Driven,
    Nothing,
}

fn role(faces: &[BlockFaces], id: BlockId) -> Role {
    let Some(kind) = faces.get(usize::from(id)).filter(|kind| id != AIR && !kind.water) else { return Role::Nothing };
    if !kind.signal.is_none() {
        return Role::Part(kind.signal);
    }
    match use_kind(faces, id) {
        UseKind::Toggles | UseKind::Presses => Role::Switch,
        UseKind::Opens => Role::Driven,
        _ if matches!(kind.shape, BlockShape::Lever | BlockShape::Button) => Role::Switch,
        _ => Role::Nothing,
    }
}

fn state(faces: &[BlockFaces], id: BlockId) -> BlockState {
    faces.get(usize::from(id)).map_or_else(BlockState::default, |kind| BlockState::from_byte(kind.state))
}

/// The way a gate or a delay at `at` sends its signal: ahead of whoever put
/// it down, the side it does not face.
pub fn front(faces: &[BlockFaces], id: BlockId) -> BlockFacing {
    state(faces, id).facing.opposite()
}

fn step(at: [i32; 3], way: BlockFacing) -> [i32; 3] {
    let s = way.step();
    [at[0] + s[0], at[1] + s[1], at[2] + s[2]]
}

/// Whether any block of `faces` is part of a circuit past a lever or a
/// button.
pub fn any(faces: &[BlockFaces]) -> bool {
    faces.iter().any(|kind| !kind.signal.is_none())
}

/// Every block that the parts round `from` join into a circuit with, by
/// touching or by links either way, with what it is: the parts and
/// switches, and the blocks they drive.
fn circuit(map: &BlockMap, faces: &[BlockFaces], links: &Links, from: &[[i32; 3]]) -> BTreeMap<[i32; 3], Role> {
    let mut into: BTreeMap<[i32; 3], Vec<[i32; 3]>> = BTreeMap::new();
    for (source, all) in links.iter() {
        for to in all {
            into.entry(*to).or_default().push(*source);
        }
    }
    let mut found: BTreeMap<[i32; 3], Role> = BTreeMap::new();
    let mut queue: VecDeque<[i32; 3]> = VecDeque::new();
    for &at in from {
        queue.push_back(at);
        for way in BlockFacing::ALL {
            queue.push_back(step(at, way));
        }
    }
    let mut parts = 0;
    while let Some(at) = queue.pop_front() {
        if found.contains_key(&at) {
            continue;
        }
        let id = map.get(at);
        let role = role(faces, id);
        found.insert(at, role);
        let (Role::Part(_) | Role::Switch) = role else { continue };
        parts += 1;
        if parts >= MOST_PARTS {
            break;
        }
        let near = BlockFacing::ALL.into_iter().map(|way| step(at, way));
        let linked = links.get(&at).into_iter().flatten().chain(into.get(&at).into_iter().flatten()).copied();
        for next in near.chain(linked) {
            if !found.contains_key(&next) {
                queue.push_back(next);
            }
        }
    }
    found
}

/// What the circuit round the blocks at `from` changed to does: each part
/// and each block it drives that is to change state, and each delay that
/// is to change. `pressed` are the pressure plates something stands on,
/// and `waiting` the delays already waiting to change.
pub fn settle(
    map: &BlockMap,
    faces: &[BlockFaces],
    links: &Links,
    from: &[[i32; 3]],
    pressed: &BTreeSet<[i32; 3]>,
    waiting: &[Waiting],
) -> Settled {
    let roles = circuit(map, faces, links, from);
    let id = |at: [i32; 3]| map.get(at);
    let mut into: BTreeMap<[i32; 3], Vec<[i32; 3]>> = BTreeMap::new();
    for (source, all) in links.iter() {
        for to in all {
            into.entry(*to).or_default().push(*source);
        }
    }
    // Each part's signal out, starting from its state.
    let mut out: BTreeMap<[i32; 3], bool> = BTreeMap::new();
    for (&at, role) in &roles {
        let on = match role {
            Role::Switch => state(faces, id(at)).is_moved(),
            Role::Part(Signal::Plate) => pressed.contains(&at),
            Role::Part(_) => state(faces, id(at)).is_moved(),
            _ => continue,
        };
        out.insert(at, on);
    }
    let gives = |out: &BTreeMap<[i32; 3], bool>, from: [i32; 3], to: [i32; 3]| -> Option<bool> {
        let on = *out.get(&from)?;
        match roles.get(&from)? {
            Role::Part(signal) if signal.points() => (step(from, front(faces, id(from))) == to).then_some(on),
            _ => Some(on),
        }
    };
    // The signals into a block: what touches it, and what is linked to it.
    let signals_in = |out: &BTreeMap<[i32; 3], bool>, at: [i32; 3], skip: Option<[i32; 3]>| -> Vec<bool> {
        let mut found = Vec::new();
        for way in BlockFacing::ALL {
            let near = step(at, way);
            if Some(near) == skip {
                continue;
            }
            // A switch gives its signal by touching only to wires and to gates and delays.
            let touching = match roles.get(&near) {
                Some(Role::Part(_)) => gives(out, near, at),
                Some(Role::Switch) => matches!(roles.get(&at), Some(Role::Part(_))).then(|| out[&near]),
                _ => None,
            };
            found.extend(touching);
        }
        for from in into.get(&at).into_iter().flatten() {
            found.extend(out.get(from).copied());
        }
        found
    };
    let mut rounds = 0;
    loop {
        let mut next = out.clone();
        // Wires, touching network by network.
        let mut seen: BTreeSet<[i32; 3]> = BTreeSet::new();
        for (&at, role) in &roles {
            if *role != Role::Part(Signal::Wire) || seen.contains(&at) {
                continue;
            }
            let mut network = vec![at];
            seen.insert(at);
            let mut index = 0;
            while index < network.len() {
                let here = network[index];
                index += 1;
                for way in BlockFacing::ALL {
                    let near = step(here, way);
                    if roles.get(&near) == Some(&Role::Part(Signal::Wire)) && seen.insert(near) {
                        network.push(near);
                    }
                }
            }
            let members: BTreeSet<[i32; 3]> = network.iter().copied().collect();
            let powered = network.iter().any(|&wire| {
                let from_outside = BlockFacing::ALL.into_iter().map(|way| step(wire, way)).any(|near| {
                    !members.contains(&near)
                        && match roles.get(&near) {
                            Some(Role::Part(_)) | Some(Role::Switch) => gives(&out, near, wire).unwrap_or(false),
                            _ => false,
                        }
                });
                let linked = into.get(&wire).into_iter().flatten().any(|from| out.get(from).copied().unwrap_or(false));
                from_outside || linked
            });
            for wire in network {
                next.insert(wire, powered);
            }
        }
        // Gates, from what came in last round.
        for (&at, role) in &roles {
            let Role::Part(signal) = *role else { continue };
            if !matches!(signal, Signal::And | Signal::Or | Signal::Not | Signal::Xor) {
                continue;
            }
            let ahead = step(at, front(faces, id(at)));
            let signals = signals_in(&out, at, Some(ahead));
            let on = signals.iter().filter(|&&on| on).count();
            next.insert(at, signal.gives(on, signals.len()));
        }
        rounds += 1;
        if next == out || rounds >= MOST_ROUNDS {
            out = next;
            break;
        }
        out = next;
    }
    let mut settled = Settled::default();
    let mut changed: BTreeSet<[i32; 3]> = BTreeSet::new();
    let mut push = |settled: &mut Settled, changes: Vec<StateChange>| {
        for change in changes {
            if changed.insert(change.at) {
                settled.changes.push(change);
            }
        }
    };
    for (&at, role) in &roles {
        match *role {
            // A plate, a wire and a gate show whether they are on.
            Role::Part(Signal::Delay) => {
                let ahead = step(at, front(faces, id(at)));
                let coming = signals_in(&out, at, Some(ahead)).into_iter().any(|on| on);
                let now = out[&at];
                let wait = waiting.iter().find(|wait| wait.at == at);
                let due = match wait {
                    Some(wait) => wait.on != coming,
                    None => coming != now,
                };
                if due {
                    let seconds = faces.get(usize::from(id(at))).map_or(1.0, |kind| f32::from(kind.press) / 100.0);
                    settled.waits.push((at, seconds, coming));
                }
            }
            Role::Part(_) => {
                let on = out[&at];
                if on != state(faces, id(at)).is_moved() {
                    let kind = faces[usize::from(id(at))];
                    let next = state(faces, id(at)).moved(kind.shape, on);
                    push(
                        &mut settled,
                        vec![StateChange { at, family: kind.family, state: next.to_byte(), animate: true }],
                    );
                }
            }
            Role::Driven => {
                // Driven by the circuit only where a part past a switch reaches it.
                let by_part = BlockFacing::ALL.into_iter().map(|way| step(at, way)).any(|near| {
                    matches!(roles.get(&near), Some(Role::Part(signal)) if !signal.points()
                        || step(near, front(faces, id(near))) == at)
                }) || into
                    .get(&at)
                    .into_iter()
                    .flatten()
                    .any(|from| matches!(roles.get(from), Some(Role::Part(_))));
                if !by_part {
                    continue;
                }
                let on = signals_in(&out, at, None).into_iter().any(|on| on);
                if on != state(faces, id(at)).is_moved() {
                    push(&mut settled, set_moved(map, faces, at, on));
                }
            }
            _ => {}
        }
    }
    settled
}

/// Whether a signal reaches the block at `at`: a part on, or a block a
/// part drives with a signal into it.
pub fn powered(
    map: &BlockMap,
    faces: &[BlockFaces],
    links: &Links,
    at: [i32; 3],
    pressed: &BTreeSet<[i32; 3]>,
) -> bool {
    let id = map.get(at);
    match role(faces, id) {
        Role::Part(Signal::Plate) => pressed.contains(&at),
        Role::Part(_) | Role::Switch => state(faces, id).is_moved(),
        Role::Driven => {
            let changes = settle(map, faces, links, &[at], pressed, &[]);
            let change = changes.changes.iter().find(|change| change.at == at);
            change.map_or(state(faces, id).is_moved(), |change| BlockState::from_byte(change.state).is_moved())
        }
        Role::Nothing => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{PART_USED, shape::BlockState};

    // Blocks by number: 1 stone, 2 wire off, 3 wire on, 4 plate off, 5 plate on, 6 and gate (facing north, so it
    // sends south) off, 7 on, 8 not gate off, 9 on, 10 lever off, 11 on, 12 door shut, 13 open, 14 delay off, 15 on.
    fn faces() -> Vec<BlockFaces> {
        let mut all = vec![BlockFaces::default(); 16];
        all[1] = BlockFaces { family: 1, ..BlockFaces::default() };
        let mut pair = |at: usize, shape: BlockShape, signal: Signal, used: bool, on: bool| {
            let state = BlockState { facing: BlockFacing::North, ..BlockState::default_for(shape) }.moved(shape, on);
            let part = if used { PART_USED } else { 0 };
            all[at] = BlockFaces {
                family: (at - usize::from(on)) as BlockId,
                shape,
                signal,
                state: state.to_byte(),
                part,
                press: 50,
                ..BlockFaces::default()
            };
        };
        for (first, shape, signal, used) in [
            (2, BlockShape::Boxes, Signal::Wire, false),
            (4, BlockShape::Boxes, Signal::Plate, false),
            (6, BlockShape::Boxes, Signal::And, false),
            (8, BlockShape::Boxes, Signal::Not, false),
            (10, BlockShape::Lever, Signal::None, true),
            (12, BlockShape::TrapDoor, Signal::None, true),
            (14, BlockShape::Boxes, Signal::Delay, false),
        ] {
            pair(first, shape, signal, used, false);
            pair(first + 1, shape, signal, used, true);
        }
        all
    }

    fn put(map: &mut BlockMap, changes: &[StateChange], faces: &[BlockFaces]) {
        for change in changes {
            let id = (0..faces.len()).find(|&id| faces[id].family == change.family && faces[id].state == change.state);
            map.set(change.at, id.unwrap() as BlockId);
        }
    }

    #[test]
    fn a_plate_stood_on_lights_the_wire_it_touches_and_opens_the_trap_door_at_its_end() {
        let faces = faces();
        let mut map = BlockMap::default();
        map.set([0, 0, 0], 4);
        for x in 1..=3 {
            map.set([x, 0, 0], 2);
        }
        map.set([4, 0, 0], 12);
        let links = Links::new();
        let none = BTreeSet::new();
        assert!(settle(&map, &faces, &links, &[[0, 0, 0]], &none, &[]).changes.is_empty(), "at rest, nothing changes");
        let pressed = BTreeSet::from([[0, 0, 0]]);
        let settled = settle(&map, &faces, &links, &[[0, 0, 0]], &pressed, &[]);
        let lit: Vec<[i32; 3]> = settled.changes.iter().map(|change| change.at).collect();
        let expected = [[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0]];
        assert_eq!(lit, expected, "the plate sinks, the wire lights and the trap door opens");
        put(&mut map, &settled.changes, &faces);
        assert!(powered(&map, &faces, &links, [4, 0, 0], &pressed));
        // Stepped off, all of it goes off again.
        let off = settle(&map, &faces, &links, &[[0, 0, 0]], &none, &[]);
        assert_eq!(off.changes.len(), 5);
        put(&mut map, &off.changes, &faces);
        assert_eq!(map.get([4, 0, 0]), 12, "shut");
        // A wire broken stops the signal past the break.
        map.set([2, 0, 0], AIR);
        let broken = settle(&map, &faces, &links, &[[2, 0, 0]], &pressed, &[]);
        let lit: Vec<[i32; 3]> = broken.changes.iter().map(|change| change.at).collect();
        assert_eq!(lit, [[0, 0, 0], [1, 0, 0]], "the plate and the wire before the break");
    }

    #[test]
    fn a_gate_sends_out_of_its_front_what_its_kind_makes_of_the_signals_into_it() {
        let faces = faces();
        let links = Links::new();
        let none = BTreeSet::new();
        // Two levers into an and gate at the middle, from east and west; it faces north, so sends south.
        let mut map = BlockMap::default();
        map.set([-1, 0, 0], 10);
        map.set([1, 0, 0], 10);
        map.set([0, 0, 0], 6);
        map.set([0, 0, 1], 12);
        let gate_on = |map: &BlockMap| {
            let settled = settle(map, &faces, &links, &[[0, 0, 0]], &none, &[]);
            settled.changes.iter().any(|change| change.at == [0, 0, 1])
        };
        assert!(!gate_on(&map), "both off");
        map.set([-1, 0, 0], 11);
        assert!(!gate_on(&map), "one of two on");
        map.set([1, 0, 0], 11);
        assert!(gate_on(&map), "both on: the trap door in front opens");
        // A block behind its front is not reached: a trap door at the side stays shut.
        map.set([0, 0, -1], 12);
        let settled = settle(&map, &faces, &links, &[[0, 0, 0]], &none, &[]);
        assert!(settled.changes.iter().all(|change| change.at != [0, 0, -1]));
        // A not gate with nothing on into it is on.
        let mut map = BlockMap::default();
        map.set([0, 0, 0], 8);
        map.set([0, 0, 1], 2);
        let settled = settle(&map, &faces, &links, &[[0, 0, 0]], &none, &[]);
        assert_eq!(settled.changes.iter().map(|change| change.at).collect::<Vec<_>>(), [[0, 0, 0], [0, 0, 1]]);
    }

    #[test]
    fn a_delay_waits_its_time_before_it_changes_and_a_link_carries_a_signal_from_a_plate() {
        let faces = faces();
        let none = BTreeSet::new();
        let mut map = BlockMap::default();
        map.set([0, 0, -1], 11);
        map.set([0, 0, 0], 14);
        let links = Links::new();
        let settled = settle(&map, &faces, &links, &[[0, 0, 0]], &none, &[]);
        assert_eq!(settled.waits, [([0, 0, 0], 0.5, true)], "its press time, then on");
        assert!(settled.changes.is_empty(), "not yet");
        // Already waiting to turn on, it asks nothing more.
        let waiting = [Waiting { at: [0, 0, 0], until: 0.5, on: true }];
        assert!(settle(&map, &faces, &links, &[[0, 0, 0]], &none, &waiting).waits.is_empty());
        // A plate linked to a trap door far off opens it.
        let mut map = BlockMap::default();
        map.set([0, 0, 0], 4);
        map.set([20, 3, 0], 12);
        let links = Links::from([([0, 0, 0], vec![[20, 3, 0]])]);
        let pressed = BTreeSet::from([[0, 0, 0]]);
        let settled = settle(&map, &faces, &links, &[[0, 0, 0]], &pressed, &[]);
        let changed: Vec<[i32; 3]> = settled.changes.iter().map(|change| change.at).collect();
        assert_eq!(changed, [[0, 0, 0], [20, 3, 0]], "the plate sinks and the trap door opens");
    }
}
