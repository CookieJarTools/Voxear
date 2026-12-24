//! How much each bone moves a cube so that it goes where the skin it was
//! made from goes. A skin's triangles stay flat however the bones move their
//! corners; a cube in the middle of one, moved by its corners' bones as much
//! as each is near, is somewhere else as soon as they turn, and further off
//! the larger the triangle: a folded wing of a few large ones comes out in
//! lumps. Each cube's shares are fitted to follow its place on the skin
//! through the model's clips.

use voxear_core::math::{Mat4, Vec3};

use super::{
    apart::PARTS,
    from_model::{Pass, Skinned},
};

/// How much of what moves two cubes must differ for them to part, where no
/// clip says how far apart that takes them.
const DIFFER: f32 = 0.25;

/// How far a share of a bone more or less than the skin's own is worth
/// following it for, in cubes.
const HOLDS: f32 = 0.35;

/// How far off the skin a cube may go moved by the skin's own bones, in
/// cubes, before those beside them on the skeleton are tried too: on a
/// large triangle between two feathers that fold apart, neither feather
/// goes the way its middle does, and the hand they are on may.
const LOST: f32 = 1.0;

/// The most bones a cube's shares are fitted among, and the most it keeps.
const AMONG: usize = 12;
const KEPT: usize = 4;

/// How many times shares are gone over.
const STEPS: usize = 40;

/// How far off the skin a cube may go to be moved by the same bones as the
/// cubes round it, in cubes, and how many times they are gone over for it.
const AGREES: f32 = 2.0;
const ROUNDS: usize = 8;

/// How much of what moves one is not what moves the other, 0 to 1.
fn differ(a: &[(u16, f32)], b: &[(u16, f32)]) -> f32 {
    let of = |all: &[(u16, f32)]| all.iter().map(|share| share.1).sum::<f32>().max(1e-9);
    let (whole_a, whole_b) = (of(a), of(b));
    let both = |&(bone, share): &(u16, f32)| {
        b.iter().find(|other| other.0 == bone).map_or(0.0, |other| (share / whole_a).min(other.1 / whole_b))
    };
    1.0 - a.iter().map(both).sum::<f32>()
}

/// Moments of a model's clips, each as how every bone moves its space, and
/// how many cubes a metre it has; and the bone each hangs from.
#[derive(Clone, Copy)]
pub(super) struct Motion<'a> {
    pub moves: &'a [Vec<Mat4>],
    pub per: f32,
    pub parents: &'a [Option<usize>],
}

impl Motion<'_> {
    /// The bones beside `bone` on the skeleton: the one it hangs from, those
    /// that hang from it, and those that hang from the same.
    fn beside(&self, bone: u16) -> impl Iterator<Item = u16> + '_ {
        let bone = usize::from(bone);
        let from = self.parents.get(bone).copied().flatten();
        let hang = move |of: Option<usize>| {
            (0..self.parents.len()).filter(move |&other| of.is_some() && self.parents[other] == of && other != bone)
        };
        from.into_iter().chain(hang(Some(bone))).chain(hang(from)).map(|bone| bone as u16)
    }

    /// How many cubes apart two sets of bones take what is at `at`, in cubes
    /// in the model's space, at most.
    pub fn apart(&self, a: &[(u16, f32)], b: &[(u16, f32)], at: Vec3) -> f32 {
        let differ = differ(a, b);
        if self.moves.is_empty() || differ < 0.01 {
            return differ / DIFFER * PARTS;
        }
        self.moves.iter().map(|moved| self.goes(moved, a, at).distance(self.goes(moved, b, at))).fold(0.0, f32::max)
    }

    /// Where bones that moved so take what is at `at`, by how much each of
    /// `shares` moves it, in cubes in the model's space.
    pub fn goes(&self, moved: &[Mat4], shares: &[(u16, f32)], at: Vec3) -> Vec3 {
        let all: f32 = shares.iter().map(|share| share.1).sum();
        if all <= 0.0 {
            return moved.first().map_or(at, |moved| moved.transform_point3(at / self.per) * self.per);
        }
        shares.iter().filter(|share| share.1 > 0.0).fold(Vec3::ZERO, |sum, &(bone, share)| {
            sum + moved[usize::from(bone)].transform_point3(at / self.per) * (share / all * self.per)
        })
    }
}

/// Where a skin's points go at each moment, in cubes, one moment's after
/// another's.
pub(super) struct Followed {
    points: usize,
    goes: Vec<Vec3>,
}

/// What moves a cube, the bones it could be moved by and how well those
/// follow the skin.
#[derive(Clone)]
pub(super) struct Fit {
    bones: Vec<u16>,
    /// The skin's own shares of them, of a whole.
    own: Vec<f32>,
    /// For each two of them, how far off the skin the one takes the cube
    /// times how far the other does, along each other, over the moments.
    together: Vec<f32>,
}

impl Followed {
    pub fn of(skin: &Skinned, motion: Motion) -> Self {
        let goes = motion.moves.iter().flat_map(|moved| {
            skin.points.iter().zip(skin.bones).map(move |(point, bones)| motion.goes(moved, bones, *point))
        });
        Self { points: skin.points.len(), goes: goes.collect() }
    }

    /// How a cube the skin passes through at `passes`, which moves it by
    /// `shares`, could follow it.
    pub fn fit(&self, skin: &Skinned, passes: &[Pass], motion: Motion, shares: &[(u16, f32)]) -> Fit {
        let mut shares = shares.to_vec();
        shares.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        shares.truncate(AMONG);
        let fit = self.fit_among(skin, passes, motion, shares.clone());
        if fit.by(&fit.best()).1 < LOST {
            return fit;
        }
        for at in 0..shares.len() {
            let more: Vec<u16> = motion.beside(shares[at].0).collect();
            for bone in more {
                if shares.len() < AMONG && shares.iter().all(|share| share.0 != bone) {
                    shares.push((bone, 0.0));
                }
            }
        }
        self.fit_among(skin, passes, motion, shares)
    }

    fn fit_among(&self, skin: &Skinned, passes: &[Pass], motion: Motion, mut shares: Vec<(u16, f32)>) -> Fit {
        shares.sort_unstable_by_key(|share| share.0);
        let all = shares.iter().map(|share| share.1).sum::<f32>().max(1e-9);
        let count = shares.len();
        let mut fit = Fit {
            bones: shares.iter().map(|share| share.0).collect(),
            own: shares.iter().map(|share| share.1 / all).collect(),
            together: vec![0.0; count * count],
        };
        if count < 2 {
            return fit;
        }
        // Its place on the skin, at rest and at each moment.
        let much: f32 = passes.iter().flat_map(|pass| pass.shares).sum::<f32>().max(1e-9);
        let place = |of: &dyn Fn(usize) -> Vec3| {
            passes.iter().fold(Vec3::ZERO, |sum, pass| {
                let corners = skin.triangles[pass.triangle as usize];
                corners
                    .into_iter()
                    .zip(pass.shares)
                    .fold(sum, |sum, (at, share)| sum + of(at as usize) * (share / much))
            })
        };
        let rest = place(&|at| skin.points[at]);
        let mut off = [Vec3::ZERO; AMONG];
        let part = 1.0 / motion.moves.len().max(1) as f32;
        for (moment, moved) in motion.moves.iter().enumerate() {
            let there = place(&|at| self.goes[moment * self.points + at]);
            for (off, bone) in off.iter_mut().zip(&fit.bones) {
                *off = motion.goes(moved, &[(*bone, 1.0)], rest) - there;
            }
            for a in 0..count {
                for b in 0..count {
                    fit.together[a * count + b] += off[a].dot(off[b]) * part;
                }
            }
        }
        fit
    }
}

impl Fit {
    /// How much each of the bones `among`, by their places, moves the cube
    /// to follow the skin best, and how far off it that is, in cubes.
    fn by(&self, among: &[usize]) -> (Vec<f32>, f32) {
        let (count, all) = (among.len(), self.bones.len());
        let together = |a: usize, b: usize| self.together[among[a] * all + among[b]];
        let whole_of = among.iter().map(|&at| self.own[at]).sum::<f32>().max(1e-6);
        let own: Vec<f32> = among.iter().map(|&at| self.own[at] / whole_of).collect();
        let hold = HOLDS * HOLDS;
        let step = 1.0 / ((0..count).map(|at| together(at, at)).sum::<f32>() + hold);
        let (mut now, mut ahead, mut pace) = (own.clone(), own.clone(), 1.0f32);
        for _ in 0..STEPS {
            let mut next: Vec<f32> = (0..count)
                .map(|a| {
                    let pull: f32 = (0..count).map(|b| together(a, b) * ahead[b]).sum();
                    ahead[a] - step * (pull + hold * (ahead[a] - own[a]))
                })
                .collect();
            whole(&mut next);
            let faster = (1.0 + (1.0 + 4.0 * pace * pace).sqrt()) * 0.5;
            ahead = next.iter().zip(&now).map(|(next, now)| next + (next - now) * (pace - 1.0) / faster).collect();
            (now, pace) = (next, faster);
        }
        let off: f32 = (0..count)
            .flat_map(|a| (0..count).map(move |b| (a, b)))
            .map(|(a, b)| now[a] * now[b] * together(a, b))
            .sum();
        (now, off.max(0.0).sqrt())
    }

    /// The four of its bones that follow the skin best, by their places: the
    /// one that matters least left out until four are left.
    fn best(&self) -> Vec<usize> {
        let mut among: Vec<usize> = (0..self.bones.len()).collect();
        while among.len() > KEPT {
            let (shares, _) = self.by(&among);
            let matters = |at: usize| shares[at] * self.together[among[at] * (self.bones.len() + 1)].sqrt();
            let least = (0..among.len()).min_by(|&a, &b| matters(a).total_cmp(&matters(b))).unwrap_or(0);
            among.remove(least);
        }
        among
    }

    fn named(&self, among: &[usize]) -> Vec<u16> {
        among.iter().map(|&at| self.bones[at]).collect()
    }

    /// How much each of the bones `among`, by their places, moves the cube, by the bones themselves.
    fn shares(&self, among: &[usize]) -> Vec<(u16, f32)> {
        self.named(among).into_iter().zip(self.by(among).0).filter(|share| share.1 > 1e-3).collect()
    }
}

/// What moves each cube of `fits`, by at most four bones each, the cubes
/// round one, whose places `round` has, by the same four where they can be:
/// a corner is moved by the bones of all the cubes round it, and only four
/// of those.
pub(super) fn settled(fits: &[Fit], round: &[Vec<usize>]) -> Vec<Vec<(u16, f32)>> {
    let mut now: Vec<Vec<usize>> = each(fits.len(), |at| fits[at].best());
    let many: Vec<usize> = (0..fits.len()).filter(|&at| fits[at].bones.len() > KEPT).collect();
    for turn in 0..ROUNDS * 2 {
        // Every other cube by turns, so two side by side do not take each other's at once.
        let these: Vec<usize> = many.iter().copied().filter(|at| at % 2 == turn % 2).collect();
        let next = each(these.len(), |place| {
            let (at, fit) = (these[place], &fits[these[place]]);
            let theirs: Vec<Vec<u16>> = round[at].iter().map(|&other| fits[other].named(&now[other])).collect();
            let mut sets: Vec<Vec<usize>> = vec![now[at].clone()];
            for set in &theirs {
                let set: Vec<usize> = (0..fit.bones.len()).filter(|&at| set.contains(&fit.bones[at])).collect();
                if !set.is_empty() && !sets.contains(&set) {
                    sets.push(set);
                }
            }
            let costs = |set: &Vec<usize>| {
                let own = fit.named(set);
                let more = theirs.iter().map(|other| {
                    (own.len() + other.iter().filter(|bone| !own.contains(bone)).count()).saturating_sub(KEPT)
                });
                fit.by(set).1 + AGREES * more.map(|more| more as f32).sum::<f32>() / theirs.len().max(1) as f32
            };
            let costs: Vec<f32> = sets.iter().map(costs).collect();
            let best = (0..sets.len()).min_by(|&a, &b| costs[a].total_cmp(&costs[b])).unwrap_or(0);
            sets.swap_remove(best)
        });
        let mut changed = 0;
        for (at, set) in these.into_iter().zip(next) {
            changed += usize::from(now[at] != set);
            now[at] = set;
        }
        if changed == 0 && turn > 0 {
            break;
        }
    }
    each(fits.len(), |at| fits[at].shares(&now[at]))
}

/// `of` each number below `count`, on as many threads as there are cores.
pub(super) fn each<T: Send>(count: usize, of: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |threads| threads.get()).clamp(1, 16);
    let share = count.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let of = &of;
        let share_of =
            |start: usize| scope.spawn(move || (start..(start + share).min(count)).map(of).collect::<Vec<T>>());
        let jobs: Vec<_> = (0..count).step_by(share).map(share_of).collect();
        jobs.into_iter().flat_map(|job| job.join().expect("a share of the cubes")).collect()
    })
}

/// The nearest shares to `shares` that are none less than nothing and add up
/// to a whole.
fn whole(shares: &mut [f32]) {
    let mut sorted = shares.to_vec();
    sorted.sort_unstable_by(|a, b| b.total_cmp(a));
    let (mut sum, mut less) = (0.0, 0.0);
    for (count, share) in sorted.iter().enumerate() {
        sum += share;
        let by = (sum - 1.0) / (count + 1) as f32;
        if share - by > 0.0 {
            less = by;
        }
    }
    shares.iter_mut().for_each(|share| *share = (*share - less).max(0.0));
}
