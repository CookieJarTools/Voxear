//! A box model's bones made otherwise than those of the model it is made
//! from: a bone merged into another, hung from another, renamed, moved, or
//! given another role ([`BoneChange`]), and a mesh put whole on one bone
//! ([`MeshOnBone`]). They are made before the clips are baked, so every clip
//! still moves the cubes as the source's bones move its skin: only which
//! bones carry the cubes, and what they turn about, are other.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use voxear_core::math::Vec3;

use super::{BoneRole, BoxBone, BoxModel};
use crate::{skeleton::Skeleton, voxel_volume::voxelize::PointBones};

/// What is made otherwise of one of the source's bones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoneChange {
    /// The source's bone, by its name there.
    pub bone: String,
    /// The bone its cubes go to in its place, as a twist bone's to the arm
    /// it is on: it is then no bone of the box model, and those under it
    /// hang from that one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// What it is called.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The source's bone it hangs from in place of its own parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// The part of the body it moves, in place of what its name says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<BoneRole>,
    /// How far the point it turns about is moved from the source's, in
    /// metres along the model's axes.
    #[serde(skip_serializing_if = "is_still")]
    pub moved: [f32; 3],
}

fn is_still(moved: &[f32; 3]) -> bool {
    *moved == [0.0; 3]
}

/// A mesh of the source that goes whole with one bone, whatever its file
/// says moves it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeshOnBone {
    pub mesh: String,
    pub bone: String,
}

/// The bones of a box model as its changes have them, each by its place in
/// the source's skeleton.
pub(super) struct Rig {
    /// The bone each one's cubes go to: itself, but for one merged.
    into: Vec<usize>,
    parents: Vec<Option<usize>>,
    names: Vec<Option<String>>,
    roles: Vec<Option<BoneRole>>,
    moved: Vec<Vec3>,
}

impl Rig {
    pub fn of(skeleton: &Skeleton, changes: &[BoneChange]) -> Result<Self> {
        let count = skeleton.bones.len();
        let find = |name: &String| skeleton.find(name).with_context(|| format!("the model has no bone called {name}"));
        let mut straight: Vec<Option<usize>> = vec![None; count];
        let mut under: Vec<Option<usize>> = vec![None; count];
        let mut names = vec![None; count];
        let mut roles = vec![None; count];
        let mut moved = vec![Vec3::ZERO; count];
        for change in changes {
            let bone = find(&change.bone)?;
            straight[bone] = change.into.as_ref().map(find).transpose()?.filter(|into| *into != bone);
            under[bone] = change.under.as_ref().map(find).transpose()?;
            names[bone] = change.name.clone().filter(|name| !name.trim().is_empty());
            roles[bone] = change.role;
            moved[bone] = Vec3::from(change.moved);
        }
        // A bone merged into one itself merged goes on to where that one goes.
        let mut into = Vec::with_capacity(count);
        for bone in 0..count {
            let last = std::iter::successors(Some(bone), |at| straight[*at]).take(count + 1).collect::<Vec<_>>();
            if last.len() > count {
                bail!("{} is merged into itself", skeleton.bones[bone].name);
            }
            into.push(last[last.len() - 1]);
        }
        // What each hangs from, past any merged into the bone itself.
        let parents: Vec<Option<usize>> = (0..count)
            .map(|bone| {
                let first = under[bone].or(skeleton.bones[bone].parent);
                std::iter::successors(first, |at| skeleton.bones[*at].parent)
                    .map(|at| into[at])
                    .find(|parent| *parent != bone)
            })
            .collect();
        for bone in (0..count).filter(|&bone| into[bone] == bone) {
            if std::iter::successors(Some(bone), |at| parents[*at]).take(count + 1).count() > count {
                bail!("{} cannot hang from a bone under it", skeleton.bones[bone].name);
            }
        }
        Ok(Self { into, parents, names, roles, moved })
    }

    /// How far each bone's turning point is moved, in metres.
    pub fn moved(&self, bone: usize) -> Vec3 {
        self.moved.get(bone).copied().unwrap_or_default()
    }

    /// Gives the skin of the bones merged to those they are merged into.
    pub fn merge_skin(&self, bones: &mut [PointBones]) {
        for moved in bones {
            let mut merged = PointBones::default();
            let mut used = 0;
            for &(bone, weight) in moved.iter().filter(|(_, weight)| *weight > 0.0) {
                let bone = self.into[usize::from(bone)] as u16;
                match merged[..used].iter_mut().find(|share| share.0 == bone) {
                    Some(share) => share.1 += weight,
                    None => {
                        merged[used] = (bone, weight);
                        used += 1;
                    }
                }
            }
            *moved = merged;
        }
    }

    /// Makes the bones of `made`, which are the source's and then any made
    /// between two, as the changes have them. Returns which each now was.
    pub fn apply(&self, made: &mut BoxModel) -> Result<Vec<usize>> {
        let count = self.into.len();
        let kept = |bone: usize| bone >= count || self.into[bone] == bone;
        let parent_of = |bone: usize, own: Option<usize>| match bone < count {
            true => self.parents[bone],
            false => own.map(|parent| self.into[parent]),
        };
        // Where each turns, in the model's space.
        let mut stands: Vec<Vec3> = Vec::with_capacity(made.bones.len());
        for bone in &made.bones {
            stands.push(bone.pivot + bone.parent.map_or(Vec3::ZERO, |parent| stands[parent]));
        }
        for (bone, stand) in stands.iter_mut().enumerate() {
            *stand += self.moved(bone) * made.pixels_per_block;
        }
        let parents: Vec<Option<usize>> =
            made.bones.iter().enumerate().map(|(at, bone)| parent_of(at, bone.parent)).collect();
        // Every parent before its children, otherwise as they were.
        let mut order: Vec<usize> = Vec::new();
        let mut placed = vec![false; made.bones.len()];
        while let Some(next) = (0..made.bones.len())
            .find(|&bone| kept(bone) && !placed[bone] && parents[bone].is_none_or(|parent| placed[parent]))
        {
            placed[next] = true;
            order.push(next);
        }
        let now = |old: usize| order.iter().position(|&at| at == old);
        let mut bones: Vec<Option<BoxBone>> = std::mem::take(&mut made.bones).into_iter().map(Some).collect();
        for &old in &order {
            let mut bone = bones[old].take().expect("each bone once");
            bone.parent = parents[old].and_then(now);
            bone.pivot = stands[old] - parents[old].map_or(Vec3::ZERO, |parent| stands[parent]);
            let by = self.moved(old) * made.pixels_per_block;
            bone.boxes.iter_mut().for_each(|cubes| cubes.from -= by);
            if let Some(name) = self.names.get(old).cloned().flatten() {
                bone.name = name.trim().to_string();
            }
            if let Some(role) = self.roles.get(old).copied().flatten() {
                bone.role = role;
            }
            if made.bones.iter().any(|other: &BoxBone| other.name == bone.name) {
                bail!("two bones are called {}", bone.name);
            }
            made.bones.push(bone);
        }
        made.renumber_bends(now);
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{Bone, BonePose};

    fn skeleton() -> Skeleton {
        let bone = |name: &str, parent| Bone { name: name.into(), parent, rest: BonePose::default() };
        Skeleton {
            bones: vec![bone("Body", None), bone("Arm", Some(0)), bone("Twist", Some(1)), bone("Hand", Some(2))],
        }
    }

    fn made() -> BoxModel {
        let mut made = BoxModel { pixels_per_block: 10.0, bones: Vec::new(), ..BoxModel::default() };
        for (at, name) in ["Body", "Arm", "Twist", "Hand"].into_iter().enumerate() {
            made.bones.push(BoxBone::new(name, at.checked_sub(1), Vec3::X * 10.0));
        }
        made
    }

    fn change(bone: &str) -> BoneChange {
        BoneChange { bone: bone.into(), ..BoneChange::default() }
    }

    #[test]
    fn a_merged_bone_is_gone_its_skin_and_the_bones_under_it_on_the_other() {
        let changes = [BoneChange { into: Some("Arm".into()), ..change("Twist") }];
        let rig = Rig::of(&skeleton(), &changes).unwrap();
        let mut skin = [[(2, 0.5), (1, 0.25), (3, 0.25), (0, 0.0)]];
        rig.merge_skin(&mut skin);
        assert_eq!(skin[0][..2], [(1, 0.75), (3, 0.25)]);
        let mut made = made();
        assert_eq!(rig.apply(&mut made).unwrap(), [0, 1, 3]);
        let hand = &made.bones[2];
        assert_eq!((hand.name.as_str(), hand.parent, hand.pivot), ("Hand", Some(1), Vec3::X * 20.0));
    }

    #[test]
    fn a_parent_merged_into_its_child_leaves_the_child_in_its_place() {
        let rig = Rig::of(&skeleton(), &[BoneChange { into: Some("Twist".into()), ..change("Arm") }]).unwrap();
        let mut made = made();
        rig.apply(&mut made).unwrap();
        assert_eq!(made.bones[1].name, "Twist");
        assert_eq!((made.bones[1].parent, made.bones[1].pivot), (Some(0), Vec3::X * 20.0));
    }

    #[test]
    fn a_bone_is_hung_renamed_moved_and_given_a_role() {
        let hand = BoneChange {
            name: Some("Paw".into()),
            under: Some("Body".into()),
            role: Some(BoneRole::Leg),
            moved: [0.0, 0.5, 0.0],
            ..change("Hand")
        };
        let mut made = made();
        made.bones[3].boxes.push(crate::ModelBox::new(Vec3::ZERO, [1; 3], [0, 0]));
        Rig::of(&skeleton(), &[hand]).unwrap().apply(&mut made).unwrap();
        let paw = made.bones.iter().find(|bone| bone.name == "Paw").unwrap();
        assert_eq!((paw.parent, paw.role, paw.pivot), (Some(0), BoneRole::Leg, Vec3::new(30.0, 5.0, 0.0)));
        assert_eq!(paw.boxes[0].from, Vec3::new(0.0, -5.0, 0.0), "its cubes where they were");
    }

    #[test]
    fn what_cannot_be_made_is_refused() {
        let refused = |changes: &[BoneChange]| match Rig::of(&skeleton(), changes) {
            Ok(rig) => rig.apply(&mut made()).unwrap_err().to_string(),
            Err(error) => error.to_string(),
        };
        let into = |bone: &str, to: &str| BoneChange { into: Some(to.into()), ..change(bone) };
        assert_eq!(refused(&[into("Arm", "Hand"), into("Hand", "Arm")]), "Arm is merged into itself");
        let under = BoneChange { under: Some("Hand".into()), ..change("Arm") };
        assert_eq!(refused(&[under]), "Arm cannot hang from a bone under it");
        assert_eq!(refused(&[into("Arm", "Leg")]), "the model has no bone called Leg");
        let named = BoneChange { name: Some("Body".into()), ..change("Hand") };
        assert_eq!(refused(&[named]), "two bones are called Body");
    }
}
