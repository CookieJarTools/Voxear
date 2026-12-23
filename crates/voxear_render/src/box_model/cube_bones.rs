//! Changing by hand which bones move a model's cubes: the Model window's
//! **Rig** mode. A stroke gives the cubes round a point to a bone
//! ([`RigStroke::Give`]), evens out what moves them, or parts and joins
//! cubes of different bones. A box whose cubes stretch keeps its cubes and
//! what moves each changes; a cube of a box that moves whole goes into a
//! box on the other bone, standing where it was.
//!
//! A model is met by a ray as it is posed ([`BoxModel::posed_cubes`]), so a
//! part is put right in the pose it is seen to be wrong in, as teeth with
//! the mouth open.

use std::collections::{HashMap, HashSet};

use voxear_core::math::{Mat4, Vec3};

use super::{
    Bend, BoxHit, BoxModel, Face, ModelBox, Voxels,
    stretch::{SIDES, beside, stretches},
};

/// What a stroke does to the cubes round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RigStroke {
    /// Has a bone move them, this much of the way from what moved them: 1
    /// for the bone alone.
    Give { bone: usize, much: f32 },
    /// Brings what moves each nearer what moves the cubes beside it.
    Smooth,
    /// Closes cubes side by side on each other where different bones move
    /// them most, so they come apart as those bones move.
    Part,
    /// Has cubes side by side share their corners again.
    Join,
}

/// A cube's place: its bone, the box on it, and where it is in the box.
type Place = (usize, usize, [u32; 3]);

/// A model's cubes in a pose, for rays to meet: those that stretch by where
/// their bones take their middles, the rest by their boxes.
pub struct PosedCubes {
    whole: BoxModel,
    bones: Vec<Mat4>,
    cubes: Vec<(Vec3, Place)>,
    size: f32,
}

impl PosedCubes {
    /// The nearest cube or box a ray meets. The face of a cube that
    /// stretches is the straight one nearest facing the ray.
    pub fn pick(&self, origin: Vec3, direction: Vec3) -> Option<BoxHit> {
        let direction = direction.try_normalize()?;
        let mut nearest = self.whole.pick(&self.bones, origin, direction);
        for &(place, (bone, index, cell)) in &self.cubes {
            // Near enough to the ray to be in its way: its corners are 0.87 of a cube from its middle.
            let along = (place - origin).dot(direction);
            let past = nearest.as_ref().is_some_and(|hit| hit.distance <= along);
            if along <= 0.0 || past || (origin + direction * along - place).length() > self.size * 0.62 {
                continue;
            }
            let towards = |face: &Face| -face.normal().dot(direction);
            let face = Face::ALL.into_iter().max_by(|a, b| towards(a).total_cmp(&towards(b)));
            nearest = Some(BoxHit {
                bone,
                index,
                face: face.unwrap_or(Face::Top),
                distance: along,
                point: place,
                pixel: None,
                cell: Some(cell),
            });
        }
        nearest
    }
}

/// The colours bones are shown in, each far from those before it.
fn bone_colour(bone: usize) -> [u8; 4] {
    let hue = (bone as f32 * 0.618_034).fract() * 6.0;
    let (value, pale) = ([1.0, 0.72, 0.88][bone % 3], [0.25, 0.4, 0.1][bone / 3 % 3]);
    let channel = |from: f32| {
        let away = ((hue + from).rem_euclid(6.0) - 3.0).abs() - 1.0;
        ((away.clamp(0.0, 1.0) * (1.0 - pale) + pale) * value * 255.0) as u8
    };
    [channel(0.0), channel(4.0), channel(2.0), 255]
}

/// How many steps of one bone's share are told apart when it is shown.
const SHADES: usize = 16;

impl BoxModel {
    /// Where each cube of the model's stretching boxes is on the one grid
    /// they share, among the cubes round it.
    fn on_grid(&self, rest: &[Mat4], within: impl Fn(Vec3) -> bool) -> HashMap<[i32; 3], Place> {
        let mut found = HashMap::new();
        for (bone, index, model_box) in self.stretching(rest) {
            let Some(cubes) = &model_box.voxels else { continue };
            let least = self.least(rest, bone, model_box);
            cubes.each(|cell, _| {
                let at = least + Vec3::from(cell.map(|at| at as f32));
                if within(at + Vec3::splat(0.5)) {
                    found.insert(at.round().as_ivec3().to_array(), (bone, index, cell));
                }
            });
        }
        found
    }

    fn stretching<'a>(&'a self, rest: &'a [Mat4]) -> impl Iterator<Item = (usize, usize, &'a ModelBox)> {
        let boxes = self.bones.iter().enumerate();
        boxes
            .flat_map(|(at, bone)| bone.boxes.iter().enumerate().map(move |(index, model_box)| (at, index, model_box)))
            .filter(|(bone, _, model_box)| stretches(&rest[*bone], model_box))
    }

    /// A box's least corner in the model's space, in pixels.
    fn least(&self, rest: &[Mat4], bone: usize, model_box: &ModelBox) -> Vec3 {
        rest[bone].w_axis.truncate() * self.pixels_per_block + model_box.from
    }

    fn bend_at(&self, (bone, index, cell): Place) -> Bend {
        let own = self.bones[bone].boxes[index].voxels.as_ref().and_then(|cubes| cubes.bend(cell));
        own.unwrap_or(Bend::whole(bone))
    }

    fn set_bend_at(&mut self, (bone, index, cell): Place, bend: Bend) {
        if let Some(cubes) = &mut self.bones[bone].boxes[index].voxels {
            cubes.set_bend(cell, bend);
        }
    }

    /// The model's cubes where `bones` take them, for rays to meet.
    pub fn posed_cubes(&self, bones: &[Mat4]) -> PosedCubes {
        let rest = self.rest_matrices();
        let moves: Vec<Mat4> = bones.iter().zip(&rest).map(|(bone, rest)| *bone * rest.inverse()).collect();
        let size = self.pixel_size();
        let mut cubes = Vec::new();
        for (bone, index, model_box) in self.stretching(&rest) {
            let Some(voxels) = &model_box.voxels else { continue };
            let least = self.least(&rest, bone, model_box);
            voxels.each(|cell, _| {
                let middle = (least + Vec3::from(cell.map(|at| at as f32)) + Vec3::splat(0.5)) * size;
                let bend = voxels.bend(cell).unwrap_or(Bend::whole(bone));
                let whole: f32 = bend.shares().map(|(_, part)| part).sum();
                let shares = bend.shares().filter(|(bone, _)| *bone < moves.len());
                let place = shares.fold(Vec3::ZERO, |sum, (bone, part)| {
                    sum + moves[bone].transform_point3(middle) * (part / whole.max(1.0))
                });
                cubes.push((place, (bone, index, cell)));
            });
        }
        // The boxes that move whole, those that stretch kept in their places so the others keep their numbers,
        // but with nothing to meet.
        let mut whole =
            BoxModel { bones: self.bones.clone(), pixels_per_block: self.pixels_per_block, ..Self::default() };
        whole.sheet = self.sheet.clone();
        for (at, bone) in whole.bones.iter_mut().enumerate() {
            for model_box in bone.boxes.iter_mut().filter(|model_box| stretches(&rest[at], model_box)) {
                model_box.voxels = Some(Voxels::filled(model_box.size, 0));
            }
        }
        PosedCubes { whole, bones: bones.to_vec(), cubes, size }
    }

    /// Where the middle of the cube met is with the model at rest, in
    /// pixels in its space: what a stroke is round.
    pub fn cube_at_rest(&self, hit: &BoxHit) -> Option<Vec3> {
        let model_box = self.bones.get(hit.bone)?.boxes.get(hit.index)?;
        let (place, reach) = self.box_place(self.rest_matrices().get(hit.bone)?, model_box);
        let each = reach * 2.0 / Vec3::from(model_box.size.map(|side| side.max(1) as f32));
        let middle = (Vec3::from(hit.cell?.map(|at| at as f32)) + Vec3::splat(0.5)) * each - reach;
        Some(place.transform_point3(middle) * self.pixels_per_block)
    }

    /// Notes that a model made from another was changed by hand since.
    pub fn changed_by_hand(&mut self) {
        if let Some(made) = &mut self.made_from {
            made.changed = true;
        }
    }

    /// The bone that moves the cube met most.
    pub fn bone_of(&self, hit: &BoxHit) -> usize {
        let cubes = self.bones.get(hit.bone).and_then(|bone| bone.boxes.get(hit.index)?.voxels.as_ref());
        let bend = cubes.zip(hit.cell).and_then(|(cubes, cell)| cubes.bend(cell));
        bend.map_or(hit.bone, Bend::most)
    }

    /// The bone across the body from one: the one standing nearest where
    /// the mirror at X = 0 shows it, itself where it is in the middle.
    pub fn bone_across(&self, bone: usize) -> usize {
        let rest = self.rest_matrices();
        let Some(place) = rest.get(bone).map(|place| place.w_axis.truncate()) else { return bone };
        if place.x.abs() < self.pixel_size() {
            return bone;
        }
        let there = place * Vec3::new(-1.0, 1.0, 1.0);
        let away = |other: usize| {
            // Of bones that stand at one place, the one as many bones down.
            let deep = |bone| std::iter::successors(Some(bone), |&at: &usize| self.bones[at].parent).count();
            rest[other].w_axis.truncate().distance(there) + deep(other).abs_diff(deep(bone)) as f32 * 1e-4
        };
        (0..rest.len()).min_by(|&a, &b| away(a).total_cmp(&away(b))).unwrap_or(bone)
    }

    /// Does `stroke` to the cubes within `radius` pixels of `middle`, in
    /// pixels in the model's space at rest. With `only`, just those that
    /// bone moves most, so a stroke along one lip leaves the other. Whether
    /// anything changed.
    pub fn rig_stroke(&mut self, middle: Vec3, radius: f32, only: Option<usize>, stroke: RigStroke) -> bool {
        let rest = self.rest_matrices();
        let radius = radius.max(0.5);
        // One further, for the cubes beside those it is done to.
        let grid = self.on_grid(&rest, |at| at.distance(middle) <= radius + 1.8);
        let mut within: Vec<([i32; 3], Place)> = grid
            .iter()
            .filter(|(at, _)| (Vec3::from(at.map(|at| at as f32)) + Vec3::splat(0.5)).distance(middle) <= radius)
            .map(|(&at, &place)| (at, place))
            .filter(|(_, place)| only.is_none_or(|bone| self.bend_at(*place).most() == bone))
            .collect();
        within.sort_unstable();
        let mut changed = false;
        match stroke {
            RigStroke::Give { bone, much } if bone < self.bones.len() => {
                for (_, place) in within {
                    let was = self.bend_at(place);
                    let given = was.towards(Bend::whole(bone), much);
                    if given != was {
                        self.set_bend_at(place, given);
                        changed = true;
                    }
                }
                return self.give_whole(&rest, (middle, radius), only, bone) || changed;
            }
            RigStroke::Give { .. } => {}
            RigStroke::Smooth => {
                let evened: Vec<(Place, Bend)> = within
                    .iter()
                    .filter_map(|&(at, place)| {
                        let own = self.bend_at(place);
                        let mut shares: Vec<(u16, f32)> = Vec::new();
                        let mut add = |bend: Bend, much: f32| {
                            shares.extend(bend.shares().map(|(bone, part)| (bone as u16, part * much)));
                        };
                        add(own, 2.0);
                        for (side, by) in SIDES.into_iter().enumerate() {
                            if let Some(&other) = grid.get(&beside(at, by)).filter(|_| own.apart >> side & 1 == 0) {
                                add(self.bend_at(other), 1.0);
                            }
                        }
                        let even = Bend { apart: own.apart, ..Bend::new(&summed(shares))? };
                        (even != own).then_some((place, even))
                    })
                    .collect();
                changed = !evened.is_empty();
                evened.into_iter().for_each(|(place, bend)| self.set_bend_at(place, bend));
            }
            RigStroke::Part | RigStroke::Join => {
                let part = stroke == RigStroke::Part;
                let mut now: HashMap<Place, Bend> = HashMap::new();
                for (at, place) in within {
                    for (side, by) in SIDES.into_iter().enumerate() {
                        let Some(&other) = grid.get(&beside(at, by)) else { continue };
                        if part && self.bend_at(place).most() == self.bend_at(other).most() {
                            continue;
                        }
                        for (place, side) in [(place, side), (other, side ^ 1)] {
                            let bend = now.entry(place).or_insert_with(|| self.bend_at(place));
                            bend.apart = bend.apart & !(1 << side) | u8::from(part) << side;
                        }
                    }
                }
                for (place, bend) in now {
                    if bend != self.bend_at(place) {
                        self.set_bend_at(place, bend);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Moves the cubes of boxes that move whole to a box on `bone`,
    /// standing where they were.
    fn give_whole(&mut self, rest: &[Mat4], ball: (Vec3, f32), only: Option<usize>, bone: usize) -> bool {
        let (middle, radius) = ball;
        let mut changed = false;
        for from in (0..self.bones.len()).filter(|&from| from != bone && only.is_none_or(|only| only == from)) {
            // Boxes put on the bone meanwhile are on another, so these keep their numbers.
            for index in 0..self.bones[from].boxes.len() {
                let model_box = &self.bones[from].boxes[index];
                let Some(cubes) = model_box.voxels.as_ref().filter(|cubes| cubes.bends().is_none()) else { continue };
                let (place, reach) = self.box_place(&rest[from], model_box);
                let each = reach * 2.0 / Vec3::from(model_box.size.map(|side| side.max(1) as f32));
                let mut taken: Vec<([u32; 3], u8)> = Vec::new();
                cubes.each(|cell, color| {
                    let at = (Vec3::from(cell.map(|at| at as f32)) + Vec3::splat(0.5)) * each - reach;
                    if (place.transform_point3(at) * self.pixels_per_block).distance(middle) <= radius {
                        taken.push((cell, color));
                    }
                });
                if taken.is_empty() {
                    continue;
                }
                changed = true;
                // Just what is taken, as a box as it is on its bone, moved to the other.
                let size = model_box.size;
                let mut moved = model_box.clone();
                let mut own = Voxels::filled(size, 0);
                taken.iter().for_each(|(cell, color)| own.set(size, cell.map(|at| at as i32), *color));
                moved.voxels = Some(own);
                if let Some(left) = &mut self.bones[from].boxes[index].voxels {
                    taken.iter().for_each(|(cell, _)| left.set(size, cell.map(|at| at as i32), 0));
                }
                self.bones[from].boxes.push(moved);
                let last = self.bones[from].boxes.len() - 1;
                if let Some(at) = self.move_box(from, last, bone) {
                    self.join_boxes(bone, at);
                }
            }
            self.bones[from].boxes.retain(|left| left.voxels.as_ref().is_none_or(|cubes| cubes.solid() > 0));
        }
        changed
    }

    /// Puts the cubes of a box into another of its bone that is on the same
    /// grid, where there is one; otherwise cuts it to its cubes.
    fn join_boxes(&mut self, bone: usize, index: usize) {
        let boxes = &self.bones[bone].boxes;
        let from = &boxes[index];
        let mut cells: Vec<([i32; 3], u8)> = Vec::new();
        let Some(cubes) = &from.voxels else { return };
        cubes.each(|cell, color| cells.push((cell.map(|at| at as i32), color)));
        let alike = |other: &ModelBox| {
            let by = from.from - other.from;
            let plain = other.voxels.as_ref().is_some_and(|cubes| cubes.bends().is_none());
            plain
                && from.rotation == Vec3::ZERO
                && other.rotation == Vec3::ZERO
                && (by - by.round()).abs().max_element() < 1e-3
        };
        if let Some(to) = (0..boxes.len()).find(|&other| other != index && alike(&boxes[other])) {
            let mut by = (from.from - boxes[to].from).round().as_ivec3().to_array();
            for (cell, color) in cells {
                let at = std::array::from_fn(|axis| cell[axis] + by[axis]);
                let grown = self.set_voxel(bone, to, at, color);
                by = std::array::from_fn(|axis| by[axis] + grown[axis]);
            }
            self.bones[bone].boxes.remove(index);
            return;
        }
        let low: [i32; 3] = std::array::from_fn(|axis| cells.iter().map(|(cell, _)| cell[axis]).min().unwrap_or(0));
        let high: [i32; 3] = std::array::from_fn(|axis| cells.iter().map(|(cell, _)| cell[axis]).max().unwrap_or(0));
        let model_box = &mut self.bones[bone].boxes[index];
        // Turned about its middle, it keeps its size, so its middle stays.
        if model_box.rotation != Vec3::ZERO {
            return;
        }
        let size: [u32; 3] = std::array::from_fn(|axis| (high[axis] - low[axis] + 1) as u32);
        model_box.voxels =
            model_box.voxels.as_ref().map(|cubes| cubes.resized(model_box.size, size, low.map(|at| -at)));
        model_box.from += Vec3::from(low.map(|at| at as f32));
        model_box.size = size;
    }

    /// The model with its cubes in the colours of the bones that move them
    /// most, or with `of`, light where that bone moves them and dark where
    /// it does not, for seeing its rig. A plain box is made one of cubes.
    pub fn shown_by_bone(&self, of: Option<usize>) -> BoxModel {
        let mut shown = self.clone();
        for bone in 0..shown.bones.len() {
            for index in 0..shown.bones[bone].boxes.len() {
                shown.to_voxels(bone, index);
            }
        }
        shown.palette = match of {
            None => (0..self.bones.len().min(255)).map(bone_colour).collect(),
            Some(_) => (0..=SHADES)
                .map(|shade| {
                    let part = shade as f32 / SHADES as f32;
                    let mix = |from: f32, to: f32| (from + (to - from) * part) as u8;
                    [mix(46.0, 255.0), mix(52.0, 176.0), mix(66.0, 48.0), 255]
                })
                .collect(),
        };
        (shown.tints, shown.glows) = Default::default();
        for (at, bone) in shown.bones.iter_mut().enumerate() {
            for model_box in &mut bone.boxes {
                let size = model_box.size;
                let Some(cubes) = &mut model_box.voxels else { continue };
                let mut colours = Vec::new();
                cubes.each(|cell, _| {
                    let bend = cubes.bend(cell).unwrap_or(Bend::whole(at));
                    let colour = match of {
                        None => bend.most() % 255,
                        Some(of) => (bend.share_of(of) * SHADES as f32).round() as usize,
                    };
                    colours.push((cell, colour as u8 + 1));
                });
                colours.into_iter().for_each(|(cell, colour)| cubes.set(size, cell.map(|at| at as i32), colour));
            }
        }
        shown
    }

    /// The colour [`shown_by_bone`](Self::shown_by_bone) shows a bone in.
    pub fn bone_shown(bone: usize) -> [u8; 4] {
        bone_colour(bone % 255)
    }

    /// Bones that move no cube, and have none under them that does.
    pub fn idle_bones(&self) -> HashSet<usize> {
        let mut used = HashSet::new();
        for (at, bone) in self.bones.iter().enumerate() {
            for model_box in &bone.boxes {
                match model_box.voxels.as_ref().and_then(Voxels::bends) {
                    Some(bends) => used.extend(bends.values().flat_map(|bend| bend.shares().map(|(bone, _)| bone))),
                    None => drop(used.insert(at)),
                }
            }
        }
        for at in (0..self.bones.len()).rev() {
            if let Some(parent) = self.bones[at].parent.filter(|_| used.contains(&at)) {
                used.insert(parent);
            }
        }
        (0..self.bones.len()).filter(|bone| !used.contains(bone)).collect()
    }
}

/// Shares with those of one bone added up.
fn summed(shares: Vec<(u16, f32)>) -> Vec<(u16, f32)> {
    let mut all: Vec<(u16, f32)> = Vec::new();
    for (bone, share) in shares {
        match all.iter_mut().find(|other| other.0 == bone) {
            Some(other) => other.1 += share,
            None => all.push((bone, share)),
        }
    }
    all
}

impl Bend {
    /// The bone that moves it most.
    pub fn most(self) -> usize {
        // Of two that move it as much, the first.
        self.shares().fold((0, 0.0), |most, share| if share.1 > most.1 { share } else { most }).0
    }

    /// How much of what moves it `bone` is, 0 to 1.
    pub fn share_of(self, bone: usize) -> f32 {
        let whole: f32 = self.shares().map(|(_, part)| part).sum();
        self.shares().filter(|share| share.0 == bone).map(|share| share.1).sum::<f32>() / whole.max(1.0)
    }

    /// Part of the way to being moved as `other`, its sides as they are.
    fn towards(self, other: Self, much: f32) -> Self {
        let much = much.clamp(0.0, 1.0);
        let of = |bend: Self, much: f32| {
            let whole: f32 = bend.shares().map(|(_, part)| part).sum::<f32>().max(1.0);
            bend.shares().map(move |(bone, part)| (bone as u16, part / whole * much)).collect::<Vec<_>>()
        };
        let shares = summed([of(self, 1.0 - much), of(other, much)].concat());
        Self { apart: self.apart, ..Self::new(&shares).unwrap_or(self) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BoxSkin;

    /// A bar of `length` cubes along X over two bones, half on each,
    /// `stretching` or not.
    fn bar(length: u32, stretching: bool) -> BoxModel {
        let mut model = BoxModel { pixels_per_block: 1.0, palette: vec![[200, 0, 0, 255]], ..BoxModel::default() };
        model.bones.clear();
        let half = length / 2;
        for (at, name) in ["Left", "Right"].into_iter().enumerate() {
            let bone = model.add_bone(name, at.checked_sub(1), Vec3::X * (half as usize * at) as f32);
            let mut cubes = ModelBox::new(Vec3::ZERO, [half, 1, 1], [0, 0]);
            let mut voxels = Voxels::filled([half, 1, 1], 1);
            if stretching {
                (0..half).for_each(|x| voxels.set_bend([x, 0, 0], Bend::whole(bone)));
            }
            (cubes.voxels, cubes.skin) = (Some(voxels), BoxSkin::Faces([None; 6]));
            model.bones[bone].boxes.push(cubes);
        }
        model
    }

    fn movers(model: &BoxModel) -> Vec<Bend> {
        let grid = model.on_grid(&model.rest_matrices(), |_| true);
        let mut cells: Vec<_> = grid.into_iter().collect();
        cells.sort_unstable();
        cells.into_iter().map(|(_, place)| model.bend_at(place)).collect()
    }

    #[test]
    fn a_stroke_gives_the_cubes_round_it_to_a_bone_and_no_others() {
        let mut model = bar(8, true);
        let give = |much| RigStroke::Give { bone: 1, much };
        assert!(model.rig_stroke(Vec3::new(2.5, 0.5, 0.5), 1.0, None, give(1.0)));
        assert_eq!(movers(&model).iter().map(|bend| bend.most()).collect::<Vec<_>>(), [0, 1, 1, 1, 1, 1, 1, 1]);
        assert!(!model.rig_stroke(Vec3::new(2.5, 0.5, 0.5), 1.0, None, give(1.0)), "they are its already");
        // Half way, both move it; and only the cubes of the bone asked for are touched.
        assert!(model.rig_stroke(Vec3::new(0.5, 0.5, 0.5), 1.0, Some(0), give(0.5)));
        let now = movers(&model);
        assert!((now[0].share_of(1) - 0.5).abs() < 0.01, "{:?}", now[0]);
        assert_eq!(now[1], Bend::whole(1));
    }

    #[test]
    fn smoothing_spreads_a_hard_edge_and_stops_at_a_parted_side() {
        let mut model = bar(8, true);
        model.rig_stroke(Vec3::new(4.0, 0.5, 0.5), 1.0, None, RigStroke::Smooth);
        let evened = movers(&model);
        assert!(evened[3].share_of(1) > 0.2 && evened[4].share_of(0) > 0.2, "{evened:?}");
        let mut parted = bar(8, true);
        assert!(parted.rig_stroke(Vec3::new(4.0, 0.5, 0.5), 1.0, None, RigStroke::Part));
        let sides: Vec<u8> = movers(&parted).iter().map(|bend| bend.apart).collect();
        assert_eq!(sides, [0, 0, 0, 1 << 1, 1 << 0, 0, 0, 0]);
        assert!(!parted.rig_stroke(Vec3::new(4.0, 0.5, 0.5), 1.0, None, RigStroke::Smooth));
        assert!(parted.rig_stroke(Vec3::new(4.0, 0.5, 0.5), 1.0, None, RigStroke::Join));
        assert_eq!(parted, bar(8, true));
    }

    #[test]
    fn a_cube_of_a_box_that_moves_whole_goes_to_a_box_on_the_other_bone() {
        let mut model = bar(8, false);
        let before = model.mesh();
        assert!(model.rig_stroke(Vec3::new(3.5, 0.5, 0.5), 0.6, None, RigStroke::Give { bone: 1, much: 1.0 }));
        let solid = |model: &BoxModel| -> Vec<usize> {
            let boxes = model.bones.iter().map(|bone| bone.boxes.iter().filter_map(|b| b.voxels.as_ref()));
            boxes.map(|boxes| boxes.map(Voxels::solid).sum()).collect()
        };
        assert_eq!(solid(&model), [3, 5]);
        assert_eq!(model.bones[1].boxes.len(), 1, "in the box it already has");
        assert_eq!((model.bones[1].boxes[0].from, model.bones[1].boxes[0].size), (-Vec3::X, [5, 1, 1]));
        let bounds = |mesh: &crate::MeshData| {
            let all = mesh.vertices.iter().map(|vertex| Vec3::from(vertex.position));
            all.fold((Vec3::MAX, Vec3::MIN), |(low, high), at| (low.min(at), high.max(at)))
        };
        assert_eq!(bounds(&model.mesh()), bounds(&before), "standing where it was");
        // A bone all of whose cubes are taken keeps no empty box.
        model.rig_stroke(Vec3::new(1.5, 0.5, 0.5), 9.0, None, RigStroke::Give { bone: 1, much: 1.0 });
        assert!(model.bones[0].boxes.is_empty());
        assert_eq!(model.idle_bones(), HashSet::new(), "the first still carries the second");
    }

    #[test]
    fn a_ray_meets_cubes_where_their_bones_take_them() {
        let model = bar(8, true);
        let mut bones = model.rest_matrices();
        let up = |x: f32, y: f32| model.posed_cubes(&[bones[0], bones[1]]).pick(Vec3::new(x, y, -9.0), Vec3::Z);
        assert_eq!(model.bone_of(&up(6.5, 0.5).unwrap()), 1);
        assert!(up(6.5, 3.5).is_none());
        bones[1] = Mat4::from_translation(Vec3::Y * 3.0) * bones[1];
        let raised = model.posed_cubes(&bones).pick(Vec3::new(6.5, 3.5, -9.0), Vec3::Z).unwrap();
        assert_eq!((raised.bone, raised.cell), (1, Some([2, 0, 0])));
        assert_eq!(model.cube_at_rest(&raised), Some(Vec3::new(6.5, 0.5, 0.5)), "where it stands at rest");
        assert!(model.posed_cubes(&bones).pick(Vec3::new(6.5, 0.5, -9.0), Vec3::Z).is_none());
    }

    #[test]
    fn bones_are_told_apart_by_colour_and_one_by_how_much_it_moves() {
        let mut model = bar(8, true);
        model.rig_stroke(Vec3::new(0.5, 0.5, 0.5), 0.6, None, RigStroke::Give { bone: 1, much: 0.5 });
        let colour = |shown: &BoxModel, bone: usize, x: i32| {
            let model_box = &shown.bones[bone].boxes[0];
            shown.voxel_color(model_box.voxels.as_ref().unwrap().get(model_box.size, [x, 0, 0]))
        };
        let all = model.shown_by_bone(None);
        assert_eq!(colour(&all, 0, 1), BoxModel::bone_shown(0));
        assert_eq!(colour(&all, 1, 1), BoxModel::bone_shown(1));
        let one = model.shown_by_bone(Some(1));
        let [none, half, whole] = [colour(&one, 0, 1), colour(&one, 0, 0), colour(&one, 1, 0)].map(|colour| colour[0]);
        assert!(none < half && half < whole);
        let far = (0..12).flat_map(|a| (0..a).map(move |b| (bone_colour(a), bone_colour(b))));
        let least = far.map(|(a, b)| (0..3).map(|c| i32::from(a[c]).abs_diff(i32::from(b[c]))).sum::<u32>()).min();
        assert!(least.unwrap() > 40, "{least:?}");
    }

    #[test]
    fn a_bone_across_the_body_is_the_one_its_mirror_stands_on() {
        let mut model = BoxModel::default();
        model.bones.clear();
        let body = model.add_bone("Body", None, Vec3::Y * 10.0);
        let one = model.add_bone("Fox L Thigh", Some(body), Vec3::new(4.0, 0.0, 0.0));
        let other = model.add_bone("Fox R Thigh", Some(body), Vec3::new(-4.0, 0.0, 0.0));
        assert_eq!([body, one, other].map(|bone| model.bone_across(bone)), [body, other, one]);
    }
}
