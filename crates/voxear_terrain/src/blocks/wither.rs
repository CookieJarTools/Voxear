//! Leaves that wither once nothing holds them.
//!
//! A tree's leaves hang on its logs: each is held while a log is within
//! [`LEAF_REACH`] blocks of it, counted leaf to leaf, face, edge or corner.
//! When a log is taken out, by a player, a script or a tree coming down,
//! the leaves round it are looked at again ([`withering`]); those no log
//! holds any longer wither, one by one over a few seconds, and drop what
//! leaves drop. Leaves put down away from any tree are never looked at, so
//! a hedge or a roof of leaves stays.

use std::collections::{HashMap, HashSet, VecDeque};

use super::fell::{LEAF_REACH, TreePart};

/// The most leaves looked through from the places a log was taken out: a
/// wood of joined crowns is more, and is left as it is.
pub const MOST_LOOKED_AT: usize = 8192;

/// The 26 ways to the blocks round one.
fn round() -> impl Iterator<Item = [i32; 3]> {
    (0..27).filter(|&d| d != 13).map(|d| [d % 3 - 1, (d / 3) % 3 - 1, d / 9 - 1])
}

fn plus(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn is_log(part: TreePart) -> bool {
    matches!(part, TreePart::Log | TreePart::OtherLog)
}

/// The leaves round the places `gone` (where logs were taken out) that no
/// log holds any longer: further than [`LEAF_REACH`] from every log, leaf
/// to leaf. `part` says what each block of the world is, any log either
/// [`TreePart::Log`] or [`TreePart::OtherLog`]. None where the leaves joined
/// to those places are more than [`MOST_LOOKED_AT`].
pub fn withering(part: &dyn Fn([i32; 3]) -> TreePart, gone: &[[i32; 3]]) -> Vec<[i32; 3]> {
    // The leaves joined to where the logs were, each once, and which of them a log touches.
    let mut leaves: Vec<[i32; 3]> = Vec::new();
    let mut seen: HashSet<[i32; 3]> = HashSet::new();
    let mut next: VecDeque<[i32; 3]> = VecDeque::new();
    for &at in gone {
        for way in round() {
            let beside = plus(at, way);
            if part(beside) == TreePart::Leaf && seen.insert(beside) {
                next.push_back(beside);
            }
        }
    }
    let mut held: VecDeque<([i32; 3], u32)> = VecDeque::new();
    while let Some(at) = next.pop_front() {
        leaves.push(at);
        if leaves.len() > MOST_LOOKED_AT {
            return Vec::new();
        }
        let mut touched = false;
        for way in round() {
            let beside = plus(at, way);
            match part(beside) {
                TreePart::Leaf if seen.insert(beside) => next.push_back(beside),
                kind if is_log(kind) => touched = true,
                _ => {}
            }
        }
        if touched {
            held.push_back((at, 1));
        }
    }
    // How far each is from a log, leaf to leaf, out to as far as leaves reach.
    let joined: HashSet<[i32; 3]> = leaves.iter().copied().collect();
    let mut far: HashMap<[i32; 3], u32> = held.iter().copied().collect();
    while let Some((at, steps)) = held.pop_front() {
        if steps >= LEAF_REACH {
            continue;
        }
        for way in round() {
            let beside = plus(at, way);
            if joined.contains(&beside) && !far.contains_key(&beside) {
                far.insert(beside, steps + 1);
                held.push_back((beside, steps + 1));
            }
        }
    }
    leaves.into_iter().filter(|at| !far.contains_key(at)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trunk at x, z up to `top`, a ball of leaves round its top.
    fn tree(parts: &mut HashMap<[i32; 3], TreePart>, x: i32, z: i32, top: i32) {
        for y in 0..=top {
            parts.insert([x, y, z], TreePart::Log);
        }
        for dy in -2i32..=2 {
            for dz in -2i32..=2 {
                for dx in -2i32..=2 {
                    let at = [x + dx, top + dy, z + dz];
                    if dx * dx + dy * dy + dz * dz <= 5 {
                        parts.entry(at).or_insert(TreePart::Leaf);
                    }
                }
            }
        }
    }

    fn part_of(parts: &HashMap<[i32; 3], TreePart>) -> impl Fn([i32; 3]) -> TreePart + '_ {
        |at| match parts.get(&at) {
            Some(part) => *part,
            None if at[1] < 0 => TreePart::Ground,
            None => TreePart::Nothing,
        }
    }

    #[test]
    fn a_crowns_leaves_wither_once_its_trunk_is_gone_and_not_those_of_a_tree_beside_it() {
        let mut parts = HashMap::new();
        tree(&mut parts, 0, 0, 6);
        tree(&mut parts, 4, 0, 6);
        let leaves = parts.values().filter(|part| **part == TreePart::Leaf).count();
        // While the trunks stand, nothing withers.
        assert!(withering(&part_of(&parts), &[[0, 6, 0]]).is_empty());
        // Its trunk taken out: its leaves wither, those within reach of the other's logs stay.
        let trunk: Vec<[i32; 3]> = (0..=6).map(|y| [0, y, 0]).collect();
        trunk.iter().for_each(|at| _ = parts.remove(at));
        let gone = withering(&part_of(&parts), &trunk);
        assert!(!gone.is_empty() && gone.len() < leaves);
        assert!(gone.iter().all(|at| parts[at] == TreePart::Leaf));
        // Each that withers is further than leaves reach from the other trunk, counted leaf to leaf.
        assert!(gone.iter().all(|at| (at[0] - 4).abs() > 1), "{gone:?}");
        assert_eq!(gone.iter().collect::<HashSet<_>>().len(), gone.len(), "each once");
    }

    #[test]
    fn leaves_reaching_a_log_leaf_to_leaf_within_five_stay_and_further_wither() {
        // A row of leaves out from a post: the first five are held, the rest wither once a log beyond is gone.
        let mut parts = HashMap::new();
        parts.insert([0, 0, 0], TreePart::OtherLog);
        for x in 1..=8 {
            parts.insert([x, 0, 0], TreePart::Leaf);
        }
        let gone = withering(&part_of(&parts), &[[9, 0, 0]]);
        let mut xs: Vec<i32> = gone.iter().map(|at| at[0]).collect();
        xs.sort();
        assert_eq!(xs, [6, 7, 8]);
        // A hedge of leaves no log was taken from is not looked at.
        let hedge: HashMap<[i32; 3], TreePart> = (0..5).map(|x| ([x, 0, 10], TreePart::Leaf)).collect();
        assert!(withering(&part_of(&hedge), &[[0, 0, 0]]).is_empty());
    }
}
