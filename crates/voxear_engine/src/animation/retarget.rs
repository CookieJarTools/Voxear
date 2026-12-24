//! Retargeting: a clip made for one model's skeleton plays on another's.
//!
//! On the same rig, it goes by name, bone by bone. Each bone the two share
//! by name turns as the clip turns it. In a clip made for this very body,
//! known by its bones being as long (see `Body`), it also moves as the clip
//! moves it, as the feathers of a wing that folds do. On another body it
//! keeps the character's own length, but for the root and hips, whose
//! travel and height the clip gives, scaled by how much taller or shorter
//! the character stands, and for bones that sit where the clip's do, which
//! move as the clip moves them. Bones the clip does not have stay at rest.
//! A clip whose file gives its bones other axes, as one saved with Z up
//! beside a model saved with Y up, is first turned to the character's (see
//! `rolled`).
//!
//! Between humanoids whose rigs name their bones otherwise, as
//! `DEF-upper_arm.L` and `upperarm_l`, it goes by their parts (see `Rig`):
//! hips, spine, neck and head, collarbones, arms, hands and fingers, legs,
//! feet and toes. Each bone turns in the model's space as its part does in
//! the clip, from how it stands at rest, so rigs whose bones point their
//! own axes otherwise move alike; and it is first turned to point at rest
//! as the clip's does, so a rig standing with its arms down plays a clip
//! made with them out. The root and hips travel as by name.

use std::sync::{Arc, Weak};

use voxear_core::math::{Mat3, Mat4, Quat, Vec3};
use voxear_ecs::World;
use voxear_render::{BonePose, Clip, ModelAnimation, Skeleton};

use super::clips::ClipSource;
use super::rig::Rig;

/// A clip made to fit a character's skeleton, the clip as it is when the
/// character is the model it was made for; kept per clip and character.
pub fn fitted(world: &mut World, source: &ClipSource, target: &Arc<ModelAnimation>) -> Arc<Clip> {
    if let Some(clip) = fitted_already(world, source, target) {
        return clip;
    }
    let clip = Arc::new(fit(source, target));
    keep_fitted(world, source, target, clip.clone());
    clip
}

/// The clip `source` made to fit `target`, made anew, as on a thread.
pub fn fit(source: &ClipSource, target: &Arc<ModelAnimation>) -> Clip {
    match Arc::ptr_eq(&source.animation, target) {
        true => source.clip().clone(),
        false => retarget(&source.animation.skeleton, source.clip(), &target.skeleton),
    }
}

/// Keeps `clip`, `source` made to fit `target`, for `fitted` to find.
pub fn keep_fitted(world: &mut World, source: &ClipSource, target: &Arc<ModelAnimation>, clip: Arc<Clip>) {
    if world.resource::<Fitted>().is_none() {
        world.insert_resource(Fitted::default());
    }
    let fitted = world.resource_mut::<Fitted>().expect("just made");
    fitted.made.retain(|made| made.source.strong_count() > 0 && made.target.strong_count() > 0);
    let made =
        Made { source: Arc::downgrade(&source.animation), index: source.index, target: Arc::downgrade(target), clip };
    fitted.made.push(made);
}

/// The clip `source` as made to fit `target`, if `fitted` has made it.
pub fn fitted_already(world: &World, source: &ClipSource, target: &Arc<ModelAnimation>) -> Option<Arc<Clip>> {
    let fitted = world.resource::<Fitted>()?;
    let found = fitted.made.iter().find(|made| {
        made.index == source.index
            && Weak::ptr_eq(&made.source, &Arc::downgrade(&source.animation))
            && Weak::ptr_eq(&made.target, &Arc::downgrade(target))
    });
    found.map(|made| made.clip.clone())
}

/// Clips made to fit skeletons other than their own.
#[derive(Default)]
struct Fitted {
    made: Vec<Made>,
}

struct Made {
    source: Weak<ModelAnimation>,
    index: usize,
    target: Weak<ModelAnimation>,
    clip: Arc<Clip>,
}

/// `clip`, made for `source`, made to play on `target`: by their humanoids'
/// parts when the two rigs name them otherwise, else by name. By name, a
/// clip made for this very body moves every bone as it is, one that slides
/// too, as the feathers of a wing that folds. On any other body, a bone
/// moves as the clip moves it only where it sits where it does in the
/// clip's skeleton, to a millimetre, as a gun's bolt or a carried gun's
/// bone keyed in another file of the same rig.
pub fn retarget(source: &Skeleton, clip: &Clip, target: &Skeleton) -> Clip {
    if let Some(pairs) = part_pairs(source, target) {
        return by_parts(source, clip, target, &pairs);
    }
    let rest = target.rest();
    let from: Vec<Option<usize>> = target.bones.iter().map(|bone| source.find(&bone.name)).collect();
    let roll = rolled(source, target, &from);
    let in_ours = |bone: usize, pose: &BonePose| match roll {
        Some(roll) => with_axes(pose, roll, source.bones[bone].parent.is_none()),
        None => *pose,
    };
    let source_rest: Vec<BonePose> = source.rest().iter().enumerate().map(|(bone, pose)| in_ours(bone, pose)).collect();
    let body = Body::of(&source_rest, &rest, &from, target);
    let sizes = sizes(target);
    // On a body of the clip's own size a bone also moves as the clip moves it where it is only as long as the clip's:
    // a file of clips stands in one of their poses, its spine slid from where the character has it at rest.
    let alike: Vec<bool> = from
        .iter()
        .zip(&rest)
        .zip(&sizes)
        .map(|((from, at_rest), size)| {
            from.is_some_and(|from| {
                let (theirs, ours) = (source_rest[from].translation * *size, at_rest.translation * *size);
                let as_long = (theirs.length() - ours.length()).abs() < 1e-3 + ours.length() * 0.01;
                match body {
                    Body::Its => true,
                    Body::AsLarge => as_long || theirs.distance(ours) < 1e-3,
                    Body::Another => theirs.distance(ours) < 1e-3,
                }
            })
        })
        .collect();
    let hips = named(target, &["hips", "pelvis"]);
    // The root by name, or else the bone all the hips hang from, as a `CG` that carries the whole body.
    let root = target.bones.iter().position(|bone| bone.name.eq_ignore_ascii_case("root")).or_else(|| {
        let mut top = hips?;
        while let Some(parent) = target.bones[top].parent {
            top = parent;
        }
        Some(top)
    });
    // A body of the clip's own size travels as the clip does, whatever pose its file stands in: one saved lying down
    // has its hips by the ground, and says nothing of how tall it is.
    let scale = match body {
        Body::Its | Body::AsLarge => 1.0,
        Body::Another => {
            height(target).zip(height(source)).filter(|(_, was)| *was > 1e-3).map_or(1.0, |(now, was)| now / was)
        }
    };
    let mut poses = Vec::with_capacity(clip.frames * rest.len());
    for frame in 0..clip.frames {
        let posed: Vec<BonePose> =
            clip.frame(frame).iter().enumerate().map(|(bone, pose)| in_ours(bone, pose)).collect();
        poses.extend(rest.iter().enumerate().map(|(bone, at_rest)| {
            let Some((source, pose)) = from[bone].and_then(|source| Some((source, posed.get(source)?))) else {
                return *at_rest;
            };
            let travels = Some(bone) == hips || Some(bone) == root;
            let translation = match (travels, alike[bone]) {
                (true, _) => pose.translation * scale,
                (false, true) => pose.translation,
                (false, false) => at_rest.translation,
            };
            // Grown or shrunk from its own size as the clip grows it from the clip's, as a squash keyed in it.
            let was = source_rest[source].scale;
            let grown = Vec3::select(was.abs().cmpgt(Vec3::splat(1e-6)), pose.scale / was, Vec3::ONE);
            BonePose { translation, rotation: pose.rotation, scale: at_rest.scale * grown }
        }));
        keep_signs(&mut poses, frame, rest.len());
    }
    Clip { name: clip.name.clone(), frames: clip.frames, poses, glow: clip.glow.clone(), shapes: clip.shapes.clone() }
}

/// Whose body a clip was made for, next to the one it plays on.
#[derive(Clone, Copy)]
enum Body {
    /// This very one: the bones that hang elsewhere in the clip's file hang
    /// there as its clips have them, folded or drawn in.
    Its,
    /// One as large.
    AsLarge,
    Another,
}

/// How much of the bones two skeletons share must be as long in both for
/// the skeletons to be one body: not all, as files of one body differ in the
/// bones that help it, such as a camera or what the hands reach for.
const MOST: f32 = 0.75;

/// How much of them must be as long to a thousandth for a clip to be made
/// for this very body. Files of one body agree so in most bones however it
/// is posed, wings folded and all; two bodies on one rig hardly in any but
/// their hands. And at least this many, as two may agree by chance.
const EXACT: f32 = 0.5;
const ENOUGH: usize = 4;

impl Body {
    fn of(source: &[BonePose], target: &[BonePose], from: &[Option<usize>], skeleton: &Skeleton) -> Self {
        let sizes = sizes(skeleton);
        let long = |bone: usize| {
            let long = |pose: &BonePose| pose.translation.length() * sizes[bone];
            Some((long(&source[from[bone]?]), long(&target[bone])))
        };
        // The legs too, which say how far the hips travel.
        let legs = leg(skeleton).into_iter().filter_map(long);
        let (theirs, ours) = legs.fold((0.0, 0.0), |(theirs, ours), leg| (theirs + leg.0, ours + leg.1));
        let places = places(source, target, from, skeleton);
        if places.is_empty() || !about((theirs - ours).abs(), ours) {
            return Self::Another;
        }
        let count = |same: fn(f32, f32) -> bool| {
            places.iter().filter(|(theirs, ours)| same((theirs.length() - ours.length()).abs(), ours.length())).count()
        };
        let exact = count(|off, length| off < 1e-5 + length * 1e-3);
        // Two people may have the same hands, which are most of their bones; their arms and legs say who is who.
        let limbs = |bone: usize| long(bone).is_none_or(|(theirs, ours)| about((theirs - ours).abs(), ours));
        if exact >= ENOUGH.max((places.len() as f32 * EXACT).ceil() as usize)
            && limb_bones(skeleton).into_iter().all(limbs)
        {
            Self::Its
        } else if count(about) as f32 >= places.len() as f32 * MOST {
            Self::AsLarge
        } else {
            Self::Another
        }
    }
}

/// The bones that say how long a humanoid's arms and legs are: none for any
/// other skeleton.
fn limb_bones(skeleton: &Skeleton) -> Vec<usize> {
    let Some(rig) = Rig::find(skeleton) else { return Vec::new() };
    let arms = rig.arms.iter().flat_map(|arm| [arm.forearm, arm.hand]);
    arms.chain(rig.legs.iter().flatten().flat_map(|leg| [leg.shin, leg.foot])).collect()
}

/// How large a metre of each bone's place is in the model at rest: what the
/// bones it hangs from are scaled by, as a file may hang a whole body of
/// small bones from one a hundred times as large.
fn sizes(skeleton: &Skeleton) -> Vec<f32> {
    let there = skeleton.model_matrices(&skeleton.rest());
    skeleton.bones.iter().map(|bone| bone.parent.map_or(1.0, |parent| there[parent].x_axis.length())).collect()
}

/// Whether two lengths, or two places a distance apart, are one within what
/// files of one body differ by.
fn about(off: f32, length: f32) -> bool {
    off < 1e-3 + length * 0.02
}

/// The bones the two skeletons share that sit away from the bone they hang
/// from, each as where it sits from it in the source and in the target, in
/// metres of the model.
/// The hips are left out: how high a root has them is how the body stands,
/// as low as the ground for one lying down, and not how large it is.
fn places(source: &[BonePose], target: &[BonePose], from: &[Option<usize>], skeleton: &Skeleton) -> Vec<(Vec3, Vec3)> {
    let hips = named(skeleton, &["hips", "pelvis"]);
    let sizes = sizes(skeleton);
    let hung = (0..target.len()).filter(|&bone| skeleton.bones[bone].parent.is_some() && Some(bone) != hips);
    hung.filter_map(|bone| {
        Some((source[from[bone]?].translation * sizes[bone], target[bone].translation * sizes[bone]))
    })
    .filter(|(_, ours)| ours.length() > 1e-3)
    .collect()
}

/// The bones of one leg, from a foot up to the one under the hips: none for
/// a skeleton that has no foot under its hips by name.
fn leg(skeleton: &Skeleton) -> Vec<usize> {
    let Some(hips) = named(skeleton, &["hips", "pelvis"]) else { return Vec::new() };
    let up = |bone: usize| std::iter::successors(Some(bone), |&at| skeleton.bones[at].parent);
    let feet = (0..skeleton.bones.len()).filter(|&bone| skeleton.bones[bone].name.to_lowercase().contains("foot"));
    let foot = feet.into_iter().find(|&foot| up(foot).any(|bone| bone == hips));
    foot.map_or_else(Vec::new, |foot| up(foot).take_while(|&bone| bone != hips).collect())
}

/// The turn from the target's bones' own axes to the source's, where one of
/// the square turns puts most bones' places from their parents in the source
/// where the target has them, and more than sit there without it: `None` for
/// skeletons whose axes agree, or whose bones sit otherwise altogether.
/// Files saved with another way up give the same bones other axes, and a
/// turn about one skeleton's axes twists the limbs of the other.
fn rolled(source: &Skeleton, target: &Skeleton, from: &[Option<usize>]) -> Option<Quat> {
    let places = places(&source.rest(), &target.rest(), from, target);
    let there = |roll: Quat| {
        let back = roll.inverse();
        places.iter().filter(|(theirs, ours)| about((back * *theirs).distance(*ours), ours.length())).count()
    };
    let (roll, most) = square_turns().map(|roll| (roll, there(roll))).max_by_key(|(_, there)| *there)?;
    // Two bones, as one alone may fall in place by chance. Many lie along the axis turned about, and sit there anyway.
    (most as f32 >= places.len() as f32 * MOST && most >= there(Quat::IDENTITY) + 2).then_some(roll)
}

/// The 24 turns that put axes on axes.
fn square_turns() -> impl Iterator<Item = Quat> {
    let ways = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];
    ways.into_iter().flat_map(move |x| {
        ways.into_iter()
            .filter(move |y| x.dot(*y) == 0.0)
            .map(move |y| Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize())
    })
}

/// A bone's pose under its parent with both bones' axes turned by `roll`, or
/// its own alone where it hangs from none.
fn with_axes(pose: &BonePose, roll: Quat, top: bool) -> BonePose {
    let back = roll.inverse();
    let sizes = Mat3::from_quat(back);
    // A square turn only changes which axis each size is along.
    let scale = Vec3::from(std::array::from_fn(|axis| sizes.row(axis).abs().dot(pose.scale)));
    match top {
        true => BonePose { translation: pose.translation, rotation: (pose.rotation * roll).normalize(), scale },
        false => BonePose {
            translation: back * pose.translation,
            rotation: (back * pose.rotation * roll).normalize(),
            scale,
        },
    }
}

/// A bone of the target played by one of the clip's, and the next bone
/// along each, which says which way it points.
struct Pair {
    target: usize,
    source: usize,
    toward: Option<(usize, usize)>,
}

/// The bones of `target` each bone of `source` plays, by their parts, for
/// two humanoids whose rigs name their hips, head and hands otherwise; none
/// for rigs that share those names, which go by name, or for a skeleton
/// that is not a humanoid's. Bones beyond the rig's that share a name, as
/// a root, pair by it.
fn part_pairs(source: &Skeleton, target: &Skeleton) -> Option<Vec<Pair>> {
    let (from, to) = (Rig::find(source)?, Rig::find(target)?);
    let key = [to.hips, to.head, to.arms[0].hand, to.arms[1].hand];
    if key.iter().all(|&bone| source.find(&target.bones[bone].name).is_some()) {
        return None;
    }
    // Chains of bones, (target, source), each pointing at the next.
    let mut chains: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut body = vec![(to.hips, from.hips)];
    let spine = |at: usize| {
        let (n, m) = (to.spine.len(), from.spine.len());
        let along = if n < 2 { m.saturating_sub(1) } else { (at * m.saturating_sub(1) + (n - 1) / 2) / (n - 1) };
        from.spine.get(along).copied()
    };
    body.extend(to.spine.iter().enumerate().filter_map(|(at, &bone)| Some((bone, spine(at)?))));
    if let (Some(neck), Some(theirs)) = (to.neck, from.neck) {
        body.push((neck, theirs));
    }
    body.push((to.head, from.head));
    chains.push(body);
    for (mine, theirs) in to.arms.iter().zip(&from.arms) {
        let mut arm = Vec::new();
        if let (Some(clavicle), Some(theirs)) = (mine.clavicle, theirs.clavicle) {
            arm.push((clavicle, theirs));
        }
        arm.extend([(mine.upper, theirs.upper), (mine.forearm, theirs.forearm), (mine.hand, theirs.hand)]);
        // The hand points at its middle knuckle, or else its index.
        let knuckle = |arm: &super::rig::Arm| arm.fingers[2].first().or_else(|| arm.fingers[1].first()).copied();
        if let (Some(knuckle), Some(theirs)) = (knuckle(mine), knuckle(theirs)) {
            arm.push((knuckle, theirs));
        }
        chains.push(arm);
        for (finger, theirs) in mine.fingers.iter().zip(&theirs.fingers) {
            chains.push(finger.iter().zip(theirs).take(3).map(|(&bone, &theirs)| (bone, theirs)).collect());
        }
    }
    if let (Some(mine), Some(theirs)) = (&to.legs, &from.legs) {
        for (mine, theirs) in mine.iter().zip(theirs) {
            let mut leg = vec![(mine.thigh, theirs.thigh), (mine.shin, theirs.shin), (mine.foot, theirs.foot)];
            if let (Some(toe), Some(theirs)) = (mine.toe, theirs.toe) {
                leg.push((toe, theirs));
            }
            chains.push(leg);
        }
    }
    let mut pairs: Vec<Pair> = Vec::new();
    for chain in &chains {
        for (at, &(target, source)) in chain.iter().enumerate() {
            let toward = chain.get(at + 1).copied();
            match pairs.iter_mut().find(|pair| pair.target == target) {
                Some(pair) => pair.toward = pair.toward.or(toward),
                None => pairs.push(Pair { target, source, toward }),
            }
        }
    }
    for (bone, named) in target.bones.iter().enumerate() {
        let theirs = source.find(&named.name).filter(|&theirs| pairs.iter().all(|pair| pair.source != theirs));
        if let Some(source) = theirs.filter(|_| pairs.iter().all(|pair| pair.target != bone)) {
            pairs.push(Pair { target: bone, source, toward: None });
        }
    }
    Some(pairs)
}

/// `clip` played on `target` by its parts: each paired bone turned in the
/// model's space as its pair turns from rest in the clip, after a turn that
/// points it at rest as its pair points; each bone's own length, but the
/// root's and hips' travel, scaled as by name; and a bone with no pair as
/// it stands at rest under its parent.
fn by_parts(source: &Skeleton, clip: &Clip, target: &Skeleton, pairs: &[Pair]) -> Clip {
    let (source_rest, target_rest) = (source.model_matrices(&source.rest()), target.model_matrices(&target.rest()));
    let turn = |m: &Mat4| m.to_scale_rotation_translation().1;
    let at = |m: &Mat4| m.w_axis.truncate();
    let mut from: Vec<Option<(usize, Quat)>> = vec![None; target.bones.len()];
    for pair in pairs {
        let lined = pair.toward.map_or(Quat::IDENTITY, |(next, theirs)| {
            let mine = (at(&target_rest[next]) - at(&target_rest[pair.target])).normalize_or_zero();
            let clips = (at(&source_rest[theirs]) - at(&source_rest[pair.source])).normalize_or_zero();
            if mine == Vec3::ZERO || clips == Vec3::ZERO {
                Quat::IDENTITY
            } else {
                Quat::from_rotation_arc(mine, clips)
            }
        });
        from[pair.target] = Some((pair.source, lined * turn(&target_rest[pair.target])));
    }
    let hips = Rig::find(target).map(|rig| rig.hips);
    let root = target.bones.iter().position(|bone| bone.name.eq_ignore_ascii_case("root"));
    let scale = height(target).zip(height(source)).filter(|(_, was)| *was > 1e-3).map_or(1.0, |(now, was)| now / was);
    let rest = target.rest();
    let mut poses = Vec::with_capacity(clip.frames * rest.len());
    for frame in 0..clip.frames {
        let posed = source.model_matrices(clip.frame(frame));
        let mut placed: Vec<Mat4> = Vec::with_capacity(rest.len());
        for (bone, named) in target.bones.iter().enumerate() {
            let parent = named.parent.map_or(Mat4::IDENTITY, |parent| placed[parent]);
            let mut local = rest[bone];
            if let Some((theirs, at_rest)) = from[bone] {
                let wanted = turn(&posed[theirs]) * turn(&source_rest[theirs]).inverse() * at_rest;
                local.rotation = (turn(&parent).inverse() * wanted).normalize();
                if Some(bone) == hips || Some(bone) == root {
                    local.translation = parent.inverse().transform_point3(at(&posed[theirs]) * scale);
                }
            }
            placed.push(parent * local.matrix());
            poses.push(local);
        }
        keep_signs(&mut poses, frame, rest.len());
    }
    Clip { name: clip.name.clone(), frames: clip.frames, poses, glow: clip.glow.clone(), shapes: clip.shapes.clone() }
}

/// Each bone's turn at frame `frame` of `poses`, `bones` a frame, written
/// with the same sign as at the frame before: `q` and `-q` are the same
/// turn, and a clip whose frames flip between them turns the long way round
/// between those frames wherever its sampling trusts the signs as stored.
fn keep_signs(poses: &mut [BonePose], frame: usize, bones: usize) {
    let Some(before) = frame.checked_sub(1) else { return };
    let (earlier, now) = poses.split_at_mut(frame * bones);
    for (pose, was) in now[..bones].iter_mut().zip(&earlier[before * bones..]) {
        if pose.rotation.dot(was.rotation) < 0.0 {
            pose.rotation = -pose.rotation;
        }
    }
}

/// The first bone whose name holds any of `parts`, ignoring case.
fn named(skeleton: &Skeleton, parts: &[&str]) -> Option<usize> {
    skeleton.bones.iter().position(|bone| parts.iter().any(|part| bone.name.to_lowercase().contains(part)))
}

/// How high a skeleton's hips stand at rest, in the model's space.
fn height(skeleton: &Skeleton) -> Option<f32> {
    let hips = named(skeleton, &["hips", "pelvis"])?;
    Some(skeleton.model_matrices(&skeleton.rest())[hips].w_axis.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_core::math::{Quat, Vec3};
    use voxear_render::Bone;

    /// A root, hips at `height`, and a leg of two bones under the hips,
    /// each `length` long.
    fn legged(height: f32, length: f32) -> Skeleton {
        let at = |translation| BonePose { translation, ..BonePose::default() };
        let bone = |name: &str, parent, rest| Bone { name: name.into(), parent, rest };
        Skeleton {
            bones: vec![
                bone("root", None, at(Vec3::ZERO)),
                bone("hips", Some(0), at(Vec3::Y * height)),
                bone("thigh", Some(1), at(Vec3::ZERO)),
                bone("shin", Some(2), at(Vec3::NEG_Y * length)),
            ],
        }
    }

    #[test]
    fn a_clip_plays_on_another_body_of_the_same_rig() {
        let source = legged(1.0, 0.5);
        let target = legged(0.8, 0.4);
        let mut frame = source.rest();
        frame[0].translation = Vec3::new(0.0, 0.0, 2.0);
        frame[1].translation = Vec3::new(0.0, 0.9, 0.0);
        frame[2].rotation = Quat::from_rotation_x(0.5);
        let clip = Clip { name: "Step".into(), frames: 1, poses: frame, glow: Vec::new(), shapes: Vec::new() };
        let fitted = retarget(&source, &clip, &target);
        let pose = fitted.frame(0);
        assert!(
            (pose[0].translation.z - 1.6).abs() < 1e-5,
            "travel scaled to the shorter body: {}",
            pose[0].translation
        );
        assert!((pose[1].translation.y - 0.72).abs() < 1e-5, "hips scaled too: {}", pose[1].translation);
        assert_eq!(pose[2].rotation, Quat::from_rotation_x(0.5), "the thigh turns as the clip turns it");
        assert_eq!(pose[3].translation, Vec3::NEG_Y * 0.4, "the shin keeps the body's own length");
    }

    /// A body carried by a bone called neither root nor hips, its two legs
    /// either side of it, each with a foot forward.
    fn beast() -> Skeleton {
        let at = |x: f32, y: f32, z: f32| BonePose { translation: Vec3::new(x, y, z), ..BonePose::default() };
        let bone = |name: &str, parent, rest| Bone { name: name.into(), parent, rest };
        Skeleton {
            bones: vec![
                bone("CG", None, at(0.0, 1.0, 0.0)),
                bone("Pelvis", Some(0), at(0.0, 0.0, 0.0)),
                bone("L Thigh", Some(1), at(0.2, 0.0, 0.0)),
                bone("L Foot", Some(2), at(0.0, -0.8, 0.1)),
                bone("R Thigh", Some(1), at(-0.2, 0.0, 0.0)),
                bone("R Foot", Some(4), at(0.0, -0.8, 0.1)),
            ],
        }
    }

    #[test]
    fn a_clip_whose_bones_have_other_axes_puts_every_limb_where_its_own_does() {
        let target = beast();
        let mut posed = target.rest();
        posed[0].translation = Vec3::new(0.3, 0.4, 2.0);
        posed[1].rotation = Quat::from_rotation_y(0.4);
        posed[2].rotation = Quat::from_euler(voxear_core::math::EulerRot::XYZ, 0.7, 0.2, 0.1);
        posed[4].scale = Vec3::new(1.0, 1.5, 1.0);
        let wanted = target.model_matrices(&posed);
        // The same clip from a file that rolls every bone a quarter turn, and stands lying down.
        let roll = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let theirs = |poses: &[BonePose]| -> Vec<BonePose> {
            poses.iter().enumerate().map(|(bone, pose)| with_axes(pose, roll, bone == 0)).collect()
        };
        let mut lying = target.rest();
        lying[0].translation.y = 0.1;
        let mut source = beast();
        for (bone, rest) in source.bones.iter_mut().zip(theirs(&lying)) {
            bone.rest = rest;
        }
        let poses = theirs(&posed);
        assert!(!source.model_matrices(&poses)[3].abs_diff_eq(wanted[3], 0.1), "its bones' axes are others");
        let clip = Clip { name: "Lie".into(), frames: 1, poses, glow: Vec::new(), shapes: Vec::new() };
        let fitted = retarget(&source, &clip, &target);
        for (bone, (fitted, wanted)) in target.model_matrices(fitted.frame(0)).iter().zip(&wanted).enumerate() {
            assert!(fitted.abs_diff_eq(*wanted, 1e-4), "{}: {fitted} for {wanted}", target.bones[bone].name);
        }
    }

    #[test]
    fn a_clip_whose_file_lies_down_does_not_send_the_hips_into_the_air() {
        let standing = |hips: f32| {
            let mut body = beast();
            body.bones[0].name = "root".into();
            body.bones[0].rest.translation = Vec3::ZERO;
            body.bones[1].rest.translation = Vec3::new(0.0, hips, 0.0);
            body
        };
        let (mut source, mut target) = (standing(0.1), standing(1.0));
        // A camera kept in the rig, which each file has where it looked from.
        for (body, at) in [(&mut source, Vec3::new(4.0, 1.0, -3.0)), (&mut target, Vec3::new(0.0, 2.0, 5.0))] {
            let rest = BonePose { translation: at, ..BonePose::default() };
            body.bones.push(Bone { name: "Camera".into(), parent: Some(0), rest });
        }
        // Up from the ground.
        let mut poses = source.rest();
        poses.extend(target.rest());
        let clip = Clip { name: "Get Up".into(), frames: 2, poses, glow: Vec::new(), shapes: Vec::new() };
        let fitted = retarget(&source, &clip, &target);
        let hips: Vec<f32> = (0..2).map(|frame| fitted.frame(frame)[1].translation.y).collect();
        assert_eq!(hips, [0.1, 1.0]);

        // On longer legs the hips go further.
        let mut taller = standing(1.8);
        for foot in [3, 5] {
            taller.bones[foot].rest.translation.y = -1.6;
        }
        let body = Body::of(&standing(0.9).rest(), &taller.rest(), &std::array::from_fn::<_, 6, _>(Some), &taller);
        assert!(matches!(body, Body::Another));
    }

    #[test]
    fn a_clips_scale_keys_play_on_another_body_of_the_same_rig() {
        let source = legged(1.0, 0.5);
        let mut target = legged(0.8, 0.4);
        target.bones[3].rest.scale = Vec3::splat(2.0);
        let mut frame = source.rest();
        frame[2].scale = Vec3::new(1.0, 0.5, 1.0);
        frame[3].scale = Vec3::splat(1.5);
        let clip = Clip { name: "Squash".into(), frames: 1, poses: frame, glow: Vec::new(), shapes: Vec::new() };
        let pose = retarget(&source, &clip, &target).frame(0).to_vec();
        assert_eq!(pose[2].scale, Vec3::new(1.0, 0.5, 1.0), "squashed as the clip squashes it");
        assert_eq!(pose[3].scale, Vec3::splat(3.0), "grown from its own size as the clip grows it from the clip's");
        assert_eq!(pose[1].scale, Vec3::ONE, "a bone the clip leaves as made stays so");
    }

    /// A bird: a body with legs, and a wing of a few feathers.
    fn bird() -> Skeleton {
        let mut bird = beast();
        let mut add = |name: &str, parent, x: f32, y: f32| {
            let rest = BonePose { translation: Vec3::new(x, y, 0.0), ..BonePose::default() };
            bird.bones.push(Bone { name: name.into(), parent: Some(parent), rest });
        };
        add("Neck", 1, 0.0, 0.3);
        add("Head", 6, 0.0, 0.2);
        add("Wing", 1, 0.3, 0.1);
        for (feather, x) in [0.1, 0.2, 0.3, 0.4].into_iter().enumerate() {
            add(&format!("Feather {feather}"), 8, x, 0.0);
        }
        bird
    }

    /// The bird's file of a clip whose feathers are all drawn in, held so for
    /// a frame and drawn in further in the next.
    fn folded() -> (Skeleton, Clip) {
        let mut source = bird();
        source.bones[9..].iter_mut().for_each(|feather| feather.rest.translation *= 0.25);
        let mut further = source.rest();
        further[9..].iter_mut().for_each(|feather| feather.translation *= 0.5);
        let poses = [source.rest(), further].concat();
        (source, Clip { name: "Fold".into(), frames: 2, poses, ..Clip::default() })
    }

    #[test]
    fn a_wing_folded_in_the_file_of_a_clip_is_folded_on_the_model() {
        let (source, clip) = folded();
        let fitted = retarget(&source, &clip, &bird());
        assert_eq!(fitted.frame(0)[11].translation.x, 0.3 * 0.25, "held where the file has it");
        assert_eq!(fitted.frame(1)[11].translation.x, 0.3 * 0.125, "drawn in further as the clip does");
        // A smaller bird on the same rig keeps its own feathers' lengths.
        let mut smaller = bird();
        smaller.bones[1..].iter_mut().for_each(|bone| bone.rest.translation *= 0.8);
        assert_eq!(retarget(&source, &clip, &smaller).frame(0)[11].translation.x, 0.3 * 0.8, "its own");
    }

    /// The same where the whole body hangs from a bone a hundred times as
    /// large, as some files have it, each bone's own place a hundredth.
    #[test]
    fn a_body_of_small_bones_under_a_large_one_is_measured_as_it_stands() {
        let small = |mut skeleton: Skeleton| {
            skeleton.bones[0].rest.scale = Vec3::splat(100.0);
            skeleton.bones[1..].iter_mut().for_each(|bone| bone.rest.translation *= 0.01);
            skeleton
        };
        let (source, _) = folded();
        let (source, target) = (small(source), small(bird()));
        let still = |skeleton: &Skeleton| Clip { frames: 1, poses: skeleton.rest(), ..Clip::default() };
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let fitted = retarget(&source, &still(&source), &target).frame(0)[11].translation.x;
        assert!(close(fitted, 0.003 * 0.25), "{fitted}: folded");
        let mut smaller = target.clone();
        smaller.bones[1..].iter_mut().for_each(|bone| bone.rest.translation *= 0.8);
        let fitted = retarget(&target, &still(&target), &smaller).frame(0)[11].translation.x;
        assert!(close(fitted, 0.003 * 0.8), "{fitted}: the smaller bird's own");
    }

    #[test]
    fn two_people_with_the_same_hands_keep_their_own_arms() {
        use crate::animation::rig::tests::body;
        let person = || {
            body(|part, side| match side {
                Some(left) => format!("{part}_{}", if left { "l" } else { "r" }),
                None => part.to_string(),
            })
        };
        let (source, mut target) = (person(), person());
        let arms = Rig::find(&target).expect("a humanoid").arms;
        for arm in &arms {
            target.bones[arm.forearm].rest.translation *= 1.2;
            target.bones[arm.hand].rest.translation *= 1.2;
        }
        let clip = Clip { frames: 1, poses: source.rest(), ..Clip::default() };
        let hand = arms[0].hand;
        assert_eq!(retarget(&source, &clip, &target).frame(0)[hand].translation, target.bones[hand].rest.translation);
    }

    #[test]
    fn bones_the_clip_lacks_stay_at_rest() {
        let source = legged(1.0, 0.5);
        let mut target = legged(1.0, 0.5);
        let rest = BonePose { rotation: Quat::from_rotation_z(0.3), ..BonePose::default() };
        target.bones.push(Bone { name: "tail".into(), parent: Some(1), rest });
        let clip = Clip { name: "Still".into(), frames: 1, poses: source.rest(), glow: Vec::new(), shapes: Vec::new() };
        assert_eq!(retarget(&source, &clip, &target).frame(0)[4], rest);
    }

    /// The same body as a source rig names it, and as another rig does with
    /// every bone's own axes turned some other way, though each stands
    /// where it did.
    fn renamed_and_turned() -> (Skeleton, Skeleton) {
        use crate::animation::rig::tests::body;
        let source = body(|part, side| match side {
            Some(left) => format!("DEF-{part}.{}", if left { "L" } else { "R" }),
            None => format!("DEF-{part}"),
        });
        let mut target = body(|part, side| match side {
            Some(left) => format!("{}_{}", part.replace('_', ""), if left { "l" } else { "r" }),
            None => part.to_string(),
        });
        let placed = target.model_matrices(&target.rest());
        let axes: Vec<Quat> = (0..target.bones.len())
            .map(|bone| Quat::from_euler(voxear_core::math::EulerRot::XYZ, bone as f32 * 0.7, bone as f32 * 1.3, -0.4))
            .collect();
        for bone in 0..target.bones.len() {
            let at = placed[bone].w_axis.truncate();
            let (parent_at, parent_axes) = target.bones[bone]
                .parent
                .map_or((Vec3::ZERO, Quat::IDENTITY), |parent| (placed[parent].w_axis.truncate(), axes[parent]));
            target.bones[bone].rest.rotation = parent_axes.inverse() * axes[bone];
            target.bones[bone].rest.translation = parent_axes.inverse() * (at - parent_at);
        }
        (source, target)
    }

    /// A humanoid's clip plays on another rig of the same build, named
    /// otherwise and with its bones' axes turned otherwise: its hands, feet
    /// and head go where the clip's do.
    #[test]
    fn a_clip_plays_by_parts_on_a_rig_named_and_turned_otherwise() {
        use crate::animation::rig::Rig;
        let (source, target) = renamed_and_turned();
        let rig = Rig::find(&source).unwrap();
        let mut frame = source.rest();
        frame[rig.arms[1].upper].rotation = Quat::from_rotation_z(-1.2);
        frame[rig.arms[0].forearm].rotation = Quat::from_rotation_y(0.9);
        let legs = rig.legs.clone().unwrap();
        frame[legs[0].thigh].rotation = Quat::from_rotation_x(-0.7);
        frame[legs[1].shin].rotation = Quat::from_rotation_x(0.8);
        frame[rig.spine[0]].rotation = Quat::from_rotation_x(0.3);
        frame[rig.hips].translation += Vec3::new(0.0, -0.1, 0.4);
        let clip = Clip { name: "Reach".into(), frames: 1, poses: frame.clone(), glow: Vec::new(), shapes: Vec::new() };
        let played = retarget(&source, &clip, &target);
        let (theirs, mine) = (source.model_matrices(&frame), target.model_matrices(played.frame(0)));
        let to = Rig::find(&target).unwrap();
        let to_legs = to.legs.clone().unwrap();
        let ends = [
            (rig.arms[0].hand, to.arms[0].hand),
            (rig.arms[1].hand, to.arms[1].hand),
            (legs[0].foot, to_legs[0].foot),
            (legs[1].toe.unwrap(), to_legs[1].toe.unwrap()),
            (rig.head, to.head),
            (rig.hips, to.hips),
        ];
        for (source_bone, target_bone) in ends {
            let off = theirs[source_bone].w_axis.truncate().distance(mine[target_bone].w_axis.truncate());
            assert!(
                off < 1e-4,
                "{} is {off} m from the clip's {}",
                target.bones[target_bone].name,
                source.bones[source_bone].name
            );
        }
    }

    /// A walk on `source`, a step every 48 frames, whose turns are
    /// written with the sign flipped every other frame, as a file may give
    /// them.
    fn walk_flipping_signs(source: &Skeleton) -> Clip {
        use crate::animation::rig::Rig;
        let rig = Rig::find(source).unwrap();
        let legs = rig.legs.clone().unwrap();
        let frames = 96;
        let mut poses = Vec::with_capacity(frames * source.bones.len());
        for frame in 0..frames {
            let swing = (frame as f32 / 48.0 * std::f32::consts::PI).sin();
            let mut pose = source.rest();
            for (side, leg) in [1.0, -1.0].into_iter().zip(&legs) {
                pose[leg.thigh].rotation = Quat::from_rotation_x(0.6 * swing * side);
                pose[leg.shin].rotation = Quat::from_rotation_x(0.5 + 0.4 * swing * side);
            }
            for (side, arm) in [-1.0, 1.0].into_iter().zip(&rig.arms) {
                pose[arm.upper].rotation =
                    Quat::from_rotation_z(1.2 * side) * Quat::from_rotation_x(0.4 * swing * side);
            }
            pose[rig.hips].translation += Vec3::new(0.0, 0.03 * swing.abs(), frame as f32 * 0.02);
            if frame % 2 == 1 {
                pose.iter_mut().for_each(|bone| bone.rotation = -bone.rotation);
            }
            poses.extend(pose);
        }
        Clip { name: "Walk".into(), frames, poses, glow: Vec::new(), shapes: Vec::new() }
    }

    /// A walk fitted to a humanoid, by name and by parts, keeps each bone's
    /// turn on one side from frame to frame, and sampled 120 times a second
    /// no bone moves more than a few centimetres a step.
    #[test]
    fn a_fitted_walk_turns_its_bones_the_short_way_between_frames() {
        use crate::animation::rig::tests::body;
        let (source, target) = renamed_and_turned();
        let walk = walk_flipping_signs(&source);
        let bigger = body(|part, side| match side {
            Some(left) => format!("DEF-{part}.{}", if left { "L" } else { "R" }),
            None => format!("DEF-{part}"),
        });
        for (how, target) in [("by name", &bigger), ("by parts", &target)] {
            let fitted = retarget(&source, &walk, target);
            for frame in 1..fitted.frames {
                for (bone, (was, now)) in fitted.frame(frame - 1).iter().zip(fitted.frame(frame)).enumerate() {
                    assert!(
                        was.rotation.dot(now.rotation) >= 0.0,
                        "{how}: {} flips sign at frame {frame}",
                        target.bones[bone].name
                    );
                }
            }
            let mut pose = target.rest();
            let mut was: Option<Vec<Vec3>> = None;
            for step in 0..=(fitted.duration() * 120.0).round() as usize {
                fitted.sample(step as f32 / 120.0, false, &mut pose);
                let now: Vec<Vec3> = target.model_matrices(&pose).iter().map(|m| m.w_axis.truncate()).collect();
                for (bone, (a, b)) in was.iter().flatten().zip(&now).enumerate() {
                    let moved = a.distance(*b);
                    assert!(moved < 0.05, "{how}: {} moved {moved} m at step {step}", target.bones[bone].name);
                }
                was = Some(now);
            }
        }
    }

    /// A gun's bolt keyed in a clip file of the gun's own rig slides as the
    /// clip slides it, though the clip is not from the gun's own file.
    #[test]
    fn a_bone_where_the_clips_is_moves_as_the_clip_moves_it() {
        let gun = |bolt: Vec3| Skeleton {
            bones: vec![
                Bone { name: "Root".into(), parent: None, rest: BonePose::default() },
                Bone {
                    name: "bolt".into(),
                    parent: Some(0),
                    rest: BonePose { translation: bolt, ..BonePose::default() },
                },
            ],
        };
        let source = gun(Vec3::new(0.0, 0.045, 0.04));
        let mut frame = source.rest();
        frame[1].translation.z -= 0.08;
        let clip = Clip { name: "Cycle".into(), frames: 1, poses: frame, glow: Vec::new(), shapes: Vec::new() };
        let pose = retarget(&source, &clip, &gun(Vec3::new(0.0, 0.0453, 0.04))).frame(0).to_vec();
        assert!((pose[1].translation.z + 0.04).abs() < 1e-6, "the bolt slides back: {}", pose[1].translation);
        let pose = retarget(&source, &clip, &gun(Vec3::new(0.0, 0.06, 0.04))).frame(0).to_vec();
        assert_eq!(pose[1].translation, Vec3::new(0.0, 0.06, 0.04), "one built otherwise keeps its own place");
    }
}
