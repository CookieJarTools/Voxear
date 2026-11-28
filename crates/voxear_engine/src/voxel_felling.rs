//! Cutting endless Voxel Volumes while the game runs ([`cut`]): the grass,
//! cover and crops of the columns a cut reaches are cut where it meets
//! them, what was under it staying, clippings flying up, and grow back over
//! the volume's `regrow` seconds, or never; and the trees whose logs it
//! cuts through are felled, what comes loose of them a body of its own.
//!
//! A felled piece ([`VoxelPieceBody`]) is an Obj with a Rigidbody, its
//! collider boxes of its logs, and its voxels a Voxel Volume of their own
//! on an Obj under it, which turns with it as it falls. It
//! hangs where it was cut until the ground's collision round it has been
//! made again without it, then is given a slight push over the edge of
//! its foot the way it was cut, gravity doing the rest. Once it has lain still a moment it rests, its leaves
//! pressed against the ground: it stays a body, which can be pushed, or is
//! stamped back into the volume where it lies, as the cut or the volume's
//! `felled` says.
//!
//! What comes loose of a tree may take a good part of a second to work out,
//! so it is worked out on a thread of its own while the game goes on: the
//! grass is cut and the kerf dug at once, and the pieces fall a few frames
//! later, once it is done ([`finish_cuts`]). A cut made of a volume while
//! one before it is still being worked out waits for it.

use std::sync::Arc;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_render::{VoxelChanges, VoxelCut, VoxelFelled, VoxelPiece, VoxelTreesLoose, VoxelVolume};
use voxear_scene::Transform;

use crate::physics::{Acoustic, Collider, ColliderBoxes, PhysicsScene, Rigidbody};

/// How many steps cut grass grows back in: each makes its columns again.
const GROW_STEPS: f32 = 16.0;
/// The most boxes a piece's collider has of its logs.
const MOST_BOXES: usize = 192;
/// How slow a piece must move to be still, in metres and in radians a
/// second (how long, its volume's [`VoxelFelling`] says); and the longest it
/// falls before it is taken as at rest all the same.
const STILL_SPEED: f32 = 0.12;
const LONGEST_FALL: f32 = 20.0;

/// What becomes of the pieces a cut makes come loose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CutPieces {
    /// They fall as bodies of their own.
    #[default]
    Fall,
    /// They are taken away: as in the editor, where nothing falls.
    Gone,
}

/// What becomes of a felled piece once it has come to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceRest {
    /// It stays a body of its own, which can be pushed and rolled.
    Stay,
    /// It becomes voxels of its volume again where it lies.
    Stamp,
    /// It is taken away: as when the game puts something of its own there.
    Remove,
}

/// How a cut is made: which way across what comes loose falls (none for
/// away from the cut), whether it falls or is taken away at once, what
/// becomes of it at rest (none for what its volume's Felled says), and
/// whether what comes loose is worked out before [`cut`] gives back, its
/// pieces in [`CutDone::pieces`], rather than on a thread of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CutOptions {
    pub toward: Option<Vec3>,
    pub pieces: CutPieces,
    pub rest: Option<PieceRest>,
    pub wait: bool,
}

/// A piece of tree a cut took loose: its Obj while it is a body (none once
/// taken away), where the middle of its logs is in the world, its size in
/// metres as it was cut, how many voxels of logs and of leaves it has, and
/// whether it has come to rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FelledPiece {
    pub obj: Option<Entity>,
    pub place: Vec3,
    pub size: Vec3,
    pub logs: usize,
    pub leaves: usize,
    pub resting: bool,
}

impl FelledPiece {
    fn of(obj: Option<Entity>, place: Vec3, piece: &VoxelPiece, resting: bool) -> Self {
        let logs = piece.logs();
        let size = Vec3::from(piece.size.map(|a| a as f32)) * piece.voxel;
        Self { obj, place, size, logs, leaves: piece.voxels.len() - logs, resting }
    }
}

/// Where a felled piece is in its fall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PieceFall {
    /// Held where it was cut while the ground's collision round it is made
    /// again without it.
    #[default]
    Waiting,
    /// Let go, to be tipped the way it was cut.
    Tipping,
    Falling,
    /// Come to rest, a body of its own.
    Resting,
}

/// How a piece is set falling once it is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PiecePush {
    /// A slight turn over the edge of its foot, as a felled tree's.
    Tip,
    /// Thrown away from `from`, in the world, at `speed` metres a second.
    Away { from: Vec3, speed: f32 },
    /// Let go, gravity doing it all.
    Drop,
}

/// A piece of a tree felled in an endless Voxel Volume, or of what was
/// built in one, falling or at rest.
#[derive(Clone, Debug)]
pub struct VoxelPieceBody {
    /// The volume it came from.
    pub volume: Entity,
    pub piece: Arc<VoxelPiece>,
    /// Where its Obj's place is in it, in metres from its box's least corner:
    /// the middle of its logs.
    pub middle: Vec3,
    /// Which way across it was cut to fall.
    pub toward: Vec3,
    /// What becomes of it at rest: none for what its volume's Felled says.
    pub rest: Option<PieceRest>,
    /// The Obj under it whose Voxel Volume holds its voxels, its corner at
    /// the least corner of the piece's box.
    pub look: Entity,
    /// How far its logs reach from its place, in metres.
    pub reach: f32,
    pub fall: PieceFall,
    /// How long it has fallen, and lain still, in seconds.
    pub falling: f32,
    pub still: f32,
    /// The edge of its foot it is pushed over, in the world, and the way
    /// across it turns about there.
    pub pivot: (Vec3, Vec3),
    /// How it is set falling.
    pub push: PiecePush,
    /// Whether it came of what was built, not of a tree.
    pub built: bool,
}

impl Component for VoxelPieceBody {}

/// What a cut did: how many volumes it reached, how many columns' grass
/// and how many voxels of logs and leaves it cut, the pieces' Objs, and how
/// many trees it cut through are still being worked out, their pieces to
/// fall once they are (and cuts waiting for one before them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CutDone {
    pub reached: usize,
    pub columns: usize,
    pub voxels: usize,
    pub pieces: Vec<FelledPiece>,
    pub working: usize,
    /// Where grass was cut, in the world, a place in each half metre or so.
    pub mown: Vec<Vec3>,
}

/// Cuts every endless Voxel Volume `cut` reaches (in the world), or
/// `only`'s alone: the grass, cover and crops of the columns it reaches,
/// and the logs and leaves, the trees felled. What comes loose falls, or
/// is taken away, and rests, as `options` say. Kept with the volume and
/// saved with its other changes.
pub fn cut(world: &mut World, cut: &VoxelCut, options: CutOptions, only: Option<Entity>) -> CutDone {
    let volumes: Vec<(Entity, Vec3)> = world
        .query_ref::<(Entity, &VoxelVolume, &Transform, Option<&voxear_scene::WorldTransform>)>()
        .without::<voxear_scene::Destroying>()
        .into_iter()
        .filter(|(entity, volume, ..)| volume.endless && only.is_none_or(|only| only == *entity))
        .map(|(entity, _, local, placed)| (entity, placed.map_or(local.position, |placed| placed.0.w_axis.truncate())))
        .collect();
    let mut done = CutDone::default();
    for (entity, corner) in volumes {
        let local = match cut {
            VoxelCut::Points(points) => VoxelCut::Points(points.iter().map(|p| *p - corner).collect()),
            VoxelCut::Ball { at, radius } => VoxelCut::Ball { at: *at - corner, radius: *radius },
            VoxelCut::Slice { at, across, radius } => {
                VoxelCut::Slice { at: *at - corner, across: *across, radius: *radius }
            }
        };
        // After the one before it, still being worked out.
        if let Some(fellings) = world.resource_mut::<Fellings>()
            && fellings.working.iter().any(|working| working.volume == entity)
        {
            fellings.waiting.push((entity, local, options));
            done.working += 1;
            continue;
        }
        cut_volume(world, entity, corner, local, options, &mut done);
    }
    done
}

/// A cut of a volume whose trees are being worked out on a thread of their
/// own: the volume's changes before the cut, after its kerf and how many
/// edits it had, with how it was made.
struct Felling {
    volume: Entity,
    cut: VoxelCut,
    options: CutOptions,
    before: Arc<VoxelChanges>,
    begun: Arc<VoxelChanges>,
    edits: usize,
    work: std::thread::JoinHandle<(VoxelTreesLoose, Vec<(VoxelPiece, Option<PieceParts>)>)>,
}

/// The cuts being worked out, and those waiting for one of the same
/// volume, in the order they were made.
#[derive(Default)]
struct Fellings {
    working: Vec<Felling>,
    waiting: Vec<(Entity, VoxelCut, CutOptions)>,
}

/// How many cuts' trees are still being worked out, or waiting for one
/// before them, their pieces to fall once they are.
pub fn working(world: &World) -> usize {
    world.resource::<Fellings>().map_or(0, |fellings| fellings.working.len() + fellings.waiting.len())
}

/// Whether `volume`'s trees are being worked out for a cut: its changes
/// are not sent to players till they are, for its pieces to go with the
/// cut.
pub(crate) fn is_working(world: &World, volume: Entity) -> bool {
    world.resource::<Fellings>().is_some_and(|fellings| fellings.working.iter().any(|f| f.volume == volume))
}

/// Cuts `entity`'s volume, its corner at `corner`, where `local` goes.
fn cut_volume(
    world: &mut World,
    entity: Entity,
    corner: Vec3,
    local: VoxelCut,
    options: CutOptions,
    done: &mut CutDone,
) {
    let Some(volume) = world.get::<VoxelVolume>(entity).cloned() else { return };
    let (mut changes, made, trees) = voxear_render::voxel_cut_begun(&volume, &local);
    if made.columns == 0 && made.voxels == 0 {
        return;
    }
    done.reached += 1;
    done.columns += made.columns;
    done.voxels += made.voxels;
    // Clippings fly up where grass was cut, unless the volume says not, as for a game that plays its own.
    let clippings = volume.felling.clippings;
    done.mown.extend(made.mown.iter().map(|at| corner + *at));
    for at in made.mown.iter().filter(|_| clippings) {
        let effect = voxear_render::EffectRef::Builtin(voxear_render::Starter::Clippings);
        crate::particles::play(world, effect, (corner + *at, Quat::IDENTITY), None, None);
    }
    let loose = match trees {
        None => VoxelTreesLoose::default(),
        Some(trees) if options.wait => trees.work(),
        // What comes loose on a thread of its own; the kerf shown at once.
        Some(trees) => {
            let begun = Arc::new(changes);
            if let Some(kept) = world.get_mut::<VoxelVolume>(entity) {
                kept.changes = begun.clone();
            }
            done.working += trees.trees();
            // The pieces' bodies' parts made there too, for those that fall.
            let (falls, roughness) = (options.pieces == CutPieces::Fall, volume.roughness);
            let work = std::thread::Builder::new()
                .name("Felling".into())
                .spawn(move || {
                    let mut loose = trees.work();
                    let pieces = std::mem::take(&mut loose.pieces);
                    let parts = pieces
                        .into_iter()
                        .map(|piece| {
                            let parts = falls.then(|| PieceParts::of(&piece, roughness));
                            (piece, parts)
                        })
                        .collect();
                    (loose, parts)
                })
                .expect("a thread to work out a felling");
            let felling = Felling {
                volume: entity,
                cut: local,
                options,
                before: volume.changes.clone(),
                begun,
                edits: volume.edits.len(),
                work,
            };
            if world.resource::<Fellings>().is_none() {
                world.insert_resource(Fellings::default());
            }
            if let Some(fellings) = world.resource_mut::<Fellings>() {
                fellings.working.push(felling);
            }
            return;
        }
    };
    loose.apply(&mut changes);
    let changes = Arc::new(changes);
    if let Some(kept) = world.get_mut::<VoxelVolume>(entity) {
        kept.changes = changes.clone();
    }
    let pieces = loose.pieces.into_iter().map(|piece| (piece, None)).collect();
    let spawned = spawn_loose(world, entity, corner, &local, options, pieces, done);
    // Every machine cuts the same, its pieces as these.
    let what = crate::voxel_sync::HintWhat::Cut { cut: local, pieces: spawned };
    crate::voxel_sync::hint_change(world, entity, &volume, &changes, what);
}

/// The pieces a cut of `entity`'s volume let loose, falling or taken away
/// as `options` say; noted in `done`, and given as their Objs.
fn spawn_loose(
    world: &mut World,
    entity: Entity,
    corner: Vec3,
    local: &VoxelCut,
    options: CutOptions,
    pieces: Vec<(VoxelPiece, Option<PieceParts>)>,
    done: &mut CutDone,
) -> Vec<Option<Entity>> {
    let middle_of_cut = match local {
        VoxelCut::Points(points) => points.iter().fold(Vec3::ZERO, |sum, p| sum + *p) / points.len().max(1) as f32,
        VoxelCut::Ball { at, .. } | VoxelCut::Slice { at, .. } => *at,
    };
    let mut spawned = Vec::new();
    for (piece, parts) in pieces {
        let place = corner + piece.low.as_vec3() * piece.voxel + piece.middle();
        let obj = match options.pieces {
            CutPieces::Gone => None,
            CutPieces::Fall => {
                Some(spawn(world, entity, corner, piece.clone(), parts, middle_of_cut + corner, options))
            }
        };
        spawned.push(obj);
        done.pieces.push(FelledPiece::of(obj, place, &piece, false));
    }
    spawned
}

/// Each frame: the cuts whose trees have been worked out take out of their
/// volumes what came loose, and let its pieces fall; then the cuts that
/// waited for them are made. Gives what they did.
pub fn finish_cuts(world: &mut World) -> CutDone {
    let mut done = CutDone::default();
    let Some(fellings) = world.resource_mut::<Fellings>() else { return done };
    let finished: Vec<Felling> = {
        let (finished, working): (Vec<Felling>, Vec<Felling>) =
            std::mem::take(&mut fellings.working).into_iter().partition(|f| f.work.is_finished());
        fellings.working = working;
        finished
    };
    for felling in finished {
        let Felling { volume: entity, cut, options, before, begun, edits, work } = felling;
        let Ok((loose, pieces)) = work.join() else {
            tracing::warn!("working out what a cut let loose of a volume's trees failed");
            continue;
        };
        let Some(corner) = corner_of(world, entity) else { continue };
        let Some(volume) = world.get_mut::<VoxelVolume>(entity) else { continue };
        // Nothing else changed the volume since: every machine cuts the same, its pieces as these.
        let alone = Arc::ptr_eq(&volume.changes, &begun);
        loose.apply(Arc::make_mut(&mut volume.changes));
        let after = volume.changes.clone();
        let spawned = spawn_loose(world, entity, corner, &cut, options, pieces, &mut done);
        if alone {
            let what = crate::voxel_sync::HintWhat::Cut { cut, pieces: spawned };
            crate::voxel_sync::hint(
                world,
                crate::voxel_sync::Hint::Changed { volume: entity, what, before, after, edits },
            );
        }
    }
    // The cuts that waited, in order, for volumes no longer being worked out.
    loop {
        let Some(fellings) = world.resource_mut::<Fellings>() else { break };
        let Some(at) =
            fellings.waiting.iter().position(|(entity, ..)| fellings.working.iter().all(|f| f.volume != *entity))
        else {
            break;
        };
        let (entity, local, options) = fellings.waiting.remove(at);
        let Some(corner) = corner_of(world, entity) else { continue };
        cut_volume(world, entity, corner, local, options, &mut done);
    }
    done
}

/// Where `entity`'s volume's corner is in the world.
fn corner_of(world: &World, entity: Entity) -> Option<Vec3> {
    let local = world.get::<Transform>(entity)?;
    let placed = world.get::<voxear_scene::WorldTransform>(entity);
    Some(placed.map_or(local.position, |placed| placed.0.w_axis.truncate()))
}

/// A piece's Obj, held where it was cut from the volume `volume` whose
/// corner is at `corner`.
fn spawn(
    world: &mut World,
    volume: Entity,
    corner: Vec3,
    piece: VoxelPiece,
    parts: Option<PieceParts>,
    cut_at: Vec3,
    options: CutOptions,
) -> Entity {
    let middle = piece.middle();
    let place = corner + piece.low.as_vec3() * piece.voxel + middle;
    // Its logs as boxes (`spawn_body`): its leaves pass through branches and the ground, and are pressed against the
    // ground where it comes to rest.
    let felling = world.get::<VoxelVolume>(volume).map(|made| made.felling).unwrap_or_default();
    let mass = (piece.logs() as f32 * piece.voxel.powi(3) * felling.wood_density).max(1.0);
    // Away from the cut, across; straight down a trunk, a way of its own.
    let away = (place - cut_at) * Vec3::new(1.0, 0.0, 1.0);
    let toward = options.toward.map(|way| way * Vec3::new(1.0, 0.0, 1.0)).filter(|way| way.length() > 1e-3);
    let toward = toward.unwrap_or(if away.length() > 0.2 {
        away
    } else {
        let turn = (place.x * 12.9898 + place.z * 78.233).sin() * 43758.545;
        Vec3::new(turn.cos(), 0.0, turn.sin())
    });
    let toward = toward.normalize();
    let pivot = (corner + piece.low.as_vec3() * piece.voxel + stump_edge(&piece, toward), Vec3::Y.cross(toward));
    let made = PieceMade { push: PiecePush::Tip, rest: options.rest, built: false, mass: Some(mass) };
    let (name, acoustic) = ("Felled tree", Acoustic::Wood);
    let entity = match parts {
        Some(parts) => spawn_body_of(world, volume, corner, piece, parts, made, name, acoustic),
        None => spawn_body(world, volume, corner, piece, made, name, acoustic),
    };
    if let Some(body) = world.get_mut::<VoxelPieceBody>(entity) {
        (body.toward, body.pivot) = (toward, pivot);
    }
    entity
}

/// How a piece's body is made: how it is set falling, what becomes of it at
/// rest, whether it is of what was built, and how heavy it is (none for
/// the piece's own mass).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PieceMade {
    pub push: PiecePush,
    pub rest: Option<PieceRest>,
    pub built: bool,
    pub mass: Option<f32>,
}

/// A piece's Obj, named `name`, held where it came loose from the volume
/// `volume` whose corner is at `corner` until the ground's collision round
/// it is made again without it, then set falling as `made` says.
pub(crate) fn spawn_body(
    world: &mut World,
    volume: Entity,
    corner: Vec3,
    piece: VoxelPiece,
    made: PieceMade,
    name: &str,
    acoustic: Acoustic,
) -> Entity {
    let roughness = world.get::<VoxelVolume>(volume).map_or(0.8, |volume| volume.roughness);
    let parts = PieceParts::of(&piece, roughness);
    spawn_body_of(world, volume, corner, piece, parts, made, name, acoustic)
}

/// What a piece's body is made of besides the piece: its logs' boxes, from
/// the least corner of its box, and its voxels as a volume of their own.
/// Made on the thread that works out a felling, as they take a few
/// milliseconds.
pub(crate) struct PieceParts {
    boxes: Vec<(Vec3, Vec3)>,
    look: VoxelVolume,
}

impl PieceParts {
    pub(crate) fn of(piece: &VoxelPiece, roughness: f32) -> Self {
        Self { boxes: piece.boxes(MOST_BOXES), look: piece_volume(piece, roughness) }
    }
}

/// [`spawn_body`] with the piece's parts made before.
#[allow(clippy::too_many_arguments)]
fn spawn_body_of(
    world: &mut World,
    volume: Entity,
    corner: Vec3,
    piece: VoxelPiece,
    parts: PieceParts,
    made: PieceMade,
    name: &str,
    acoustic: Acoustic,
) -> Entity {
    let middle = piece.middle();
    let place = corner + piece.low.as_vec3() * piece.voxel + middle;
    let boxes: Vec<(Vec3, Vec3)> = parts.boxes.into_iter().map(|(at, half)| (at - middle, half)).collect();
    let mass = made.mass.unwrap_or(piece.mass).max(1.0);
    let key =
        place.to_array().iter().fold(piece.voxels.len() as u64, |key, a| key.rotate_left(17) ^ u64::from(a.to_bits()));
    let collider = Collider { friction: 0.8, acoustic, ..Collider::default() };
    let rigidbody = Rigidbody { mass, kinematic: true, angular_drag: 0.3, ..Rigidbody::default() };
    let reach = boxes.iter().map(|(at, half)| at.length() + half.length()).fold(0.0, f32::max);
    let piece = Arc::new(piece);
    let entity = world.spawn((Transform::from_position(place), voxear_scene::Name(name.into())));
    // Its voxels, as a volume of their own as large as its box, its corner the box's, turned with the body.
    let look = world.spawn((Transform::from_position(-middle), voxear_scene::Name(format!("{name} voxels"))));
    world.insert(look, voxear_scene::Parent(entity));
    world.insert(look, parts.look);
    let body = VoxelPieceBody {
        volume,
        piece,
        middle,
        toward: Vec3::X,
        rest: made.rest,
        look,
        pivot: (place, Vec3::Z),
        reach,
        fall: PieceFall::Waiting,
        falling: 0.0,
        still: 0.0,
        push: made.push,
        built: made.built,
    };
    world.insert(entity, collider);
    world.insert(entity, ColliderBoxes { key, boxes: boxes.into() });
    world.insert(entity, rigidbody);
    world.insert(entity, body);
    entity
}

/// A piece the server let loose, shown on a player's machine (see
/// `voxel_sync`): a body held where the server puts it, its logs' boxes for
/// others to meet, and its voxels a volume under it, at `place` in the
/// world. Its number is the caller's to set.
pub(crate) fn spawn_shown(
    world: &mut World,
    volume: Entity,
    piece: Arc<VoxelPiece>,
    middle: Vec3,
    place: (Vec3, Quat),
    built: bool,
) -> Entity {
    let (name, acoustic) = if built { ("Fallen piece", Acoustic::Brick) } else { ("Felled tree", Acoustic::Wood) };
    let boxes: Vec<(Vec3, Vec3)> = piece.boxes(MOST_BOXES).into_iter().map(|(at, half)| (at - middle, half)).collect();
    let key = place.0.to_array().iter().fold(piece.voxels.len() as u64, |key, a| {
        key.rotate_left(17) ^ u64::from(a.to_bits())
    });
    let roughness = world.get::<VoxelVolume>(volume).map_or(0.8, |volume| volume.roughness);
    let mut placed = Transform::from_position(place.0);
    placed.rotation = place.1;
    let entity = world.spawn((placed, voxear_scene::Name(name.into())));
    let look = world.spawn((Transform::from_position(-middle), voxear_scene::Name(format!("{name} voxels"))));
    world.insert(look, voxear_scene::Parent(entity));
    world.insert(look, piece_volume(&piece, roughness));
    world.insert(entity, Collider { friction: 0.8, acoustic, ..Collider::default() });
    world.insert(entity, ColliderBoxes { key, boxes: boxes.into() });
    world.insert(entity, Rigidbody { mass: piece.mass.max(1.0), kinematic: true, ..Rigidbody::default() });
    world.insert(entity, crate::voxel_sync::ShownPiece { id: 0, volume, piece, middle, look });
    entity
}

/// Makes a shown piece's voxels `piece`, as the server's were pressed or
/// chipped.
pub(crate) fn reshape_shown(world: &mut World, entity: Entity, piece: Arc<VoxelPiece>) {
    let Some(shown) = world.get::<crate::voxel_sync::ShownPiece>(entity).cloned() else { return };
    let roughness = world.get::<VoxelVolume>(shown.look).map_or(0.8, |look| look.roughness);
    world.insert(shown.look, piece_volume(&piece, roughness));
    if let Some(kept) = world.get_mut::<crate::voxel_sync::ShownPiece>(entity) {
        kept.piece = piece;
    }
}

/// Takes a shown piece away: its voxels kept a moment longer at `stamped`
/// where it was stamped back into its volume, else at once.
pub(crate) fn let_go_shown(world: &mut World, entity: Entity, stamped: Option<(Vec3, Quat)>) {
    let Some(shown) = world.get::<crate::voxel_sync::ShownPiece>(entity).cloned() else { return };
    world.despawn(entity);
    match stamped {
        Some((position, rotation)) => linger(world, shown.look, position, rotation, shown.middle),
        None => drop(world.despawn(shown.look)),
    }
}

/// A piece's voxels as a Voxel Volume of a set size, as large as its box,
/// its voxels the piece's own in their colours, as rough as the volume it
/// came from.
pub fn piece_volume(piece: &VoxelPiece, roughness: f32) -> VoxelVolume {
    let model = piece_model(piece, Vec3::ZERO);
    let stamp = voxear_render::VoxelStamp { model: Arc::new(model), at: Vec3::ZERO, turn: 0.0, scale: 1.0 };
    VoxelVolume {
        size: Vec3::from(piece.size.map(|a| a as f32)) * piece.voxel,
        voxels_per_metre: (1.0 / piece.voxel).round() as u32,
        roughness,
        ground: None,
        stamps: vec![stamp],
        ..VoxelVolume::default()
    }
}

/// Moves the felled pieces on, after each physics step: those waiting let
/// go once the ground round them is made again without them, those let go
/// tipped, and those that have lain still a moment at rest, stamped back
/// into their volume where they lie if it says so.
pub fn fall(world: &mut World, dt: f32) {
    // The voxels of pieces stamped back are let go once the volume has made them its own.
    let lingering: Vec<(Entity, f32)> =
        world.query_ref::<(Entity, &Lingering)>().into_iter().map(|(entity, left)| (entity, left.0 - dt)).collect();
    for (entity, left) in lingering {
        if left <= 0.0 {
            world.despawn(entity);
        } else if let Some(kept) = world.get_mut::<Lingering>(entity) {
            kept.0 = left;
        }
    }
    let found: Vec<(Entity, VoxelPieceBody)> =
        world.query_ref::<(Entity, &VoxelPieceBody)>().into_iter().map(|(e, body)| (e, body.clone())).collect();
    if found.is_empty() {
        return;
    }
    let Some(mut physics) = world.remove_resource::<PhysicsScene>() else { return };
    let mut stamp = Vec::new();
    let mut crush = Vec::new();
    for (entity, mut body) in found {
        let Some(place) = world.get::<Transform>(entity).map(|t| (t.position, t.rotation)) else { continue };
        match body.fall {
            PieceFall::Waiting => {
                // Where it may fall: round it and under it.
                let (low, high) =
                    (place.0 - body.reach - 1.0, place.0 + Vec3::new(body.reach + 1.0, 1.0, body.reach + 1.0));
                if physics.body(entity).is_some() && physics.voxels_ready(body.volume, low, high) {
                    if let Some(rigidbody) = world.get_mut::<Rigidbody>(entity) {
                        rigidbody.kinematic = false;
                    }
                    body.fall = PieceFall::Tipping;
                }
            }
            PieceFall::Tipping => {
                // Made again as a dynamic body: a slight push over the edge of its foot the way it was cut, as the
                // blow that cut it would give, and gravity does the rest.
                if let Some(id) = physics.body(entity) {
                    let (linear, turn) = match body.push {
                        PiecePush::Tip => {
                            let (point, axis) = body.pivot;
                            let push = world.get::<VoxelVolume>(body.volume).map_or(0.6, |volume| volume.felling.push);
                            let turn = axis * push;
                            (turn.cross(place.0 - point), turn)
                        }
                        PiecePush::Away { from, speed } => {
                            let away = (place.0 - from).normalize_or(Vec3::Y);
                            // A tumble of its own about the way it flies.
                            let spin = away.cross(Vec3::Y).normalize_or(Vec3::X) * speed * 0.3;
                            (away * speed, spin)
                        }
                        PiecePush::Drop => (Vec3::ZERO, Vec3::ZERO),
                    };
                    physics.world_mut().set_active(id, true);
                    physics.world_mut().set_velocity(id, linear, turn);
                    body.fall = PieceFall::Falling;
                }
            }
            PieceFall::Falling => {
                body.falling += dt;
                let (linear, angular) =
                    physics.body(entity).map_or((Vec3::ZERO, Vec3::ZERO), |id| physics.world().velocity(id));
                let asleep = physics.body(entity).is_some_and(|id| !physics.world().is_active(id));
                body.still = if asleep || (linear.length() < STILL_SPEED && angular.length() < STILL_SPEED) {
                    body.still + dt
                } else {
                    0.0
                };
                let rest_after = world.get::<VoxelVolume>(body.volume).map_or(1.0, |volume| volume.felling.rest_after);
                // A hinged piece rests only once it, and all hinged beyond it, has stopped bending.
                if world.get::<crate::voxel_collapse::PieceHinge>(entity).is_some_and(|hinge| !hinge.settled) {
                    body.still = 0.0;
                }
                if (body.still >= rest_after && body.falling > 0.5) || body.falling > LONGEST_FALL {
                    body.fall = PieceFall::Resting;
                    crush.push(entity);
                    let felled = world.get::<VoxelVolume>(body.volume).map(|volume| match volume.felled {
                        VoxelFelled::Body => PieceRest::Stay,
                        VoxelFelled::Stamped => PieceRest::Stamp,
                    });
                    match body.rest.or(felled) {
                        Some(PieceRest::Stamp) => stamp.push((entity, Some(body.clone()), place)),
                        Some(PieceRest::Remove) => stamp.push((entity, None, place)),
                        _ => {}
                    }
                }
            }
            PieceFall::Resting => {}
        }
        if let Some(kept) = world.get_mut::<VoxelPieceBody>(entity) {
            *kept = body;
        }
    }
    world.insert_resource(physics);
    // Its leaves pressed against the ground where it lies, before anything else becomes of it.
    for entity in crush {
        crush_leaves(world, entity);
    }
    let stamp: Vec<_> = stamp
        .into_iter()
        .map(|(entity, body, place)| (entity, body.and_then(|_| world.get::<VoxelPieceBody>(entity).cloned()), place))
        .collect();
    for (entity, body, (position, rotation)) in stamp {
        match body {
            Some(body) => {
                stamp_back(world, entity, &body, position, rotation);
                let look = body.look;
                world.despawn(entity);
                linger(world, look, position, rotation, body.middle);
            }
            None => {
                let look = world.get::<VoxelPieceBody>(entity).map(|body| body.look);
                look.map(|look| world.despawn(look));
                world.despawn(entity);
            }
        }
    }
}

/// How long the voxels of a piece stamped back are still drawn as its own,
/// in seconds, while its volume makes them again as its own.
const LINGER: f32 = 1.0;

/// Marks the Voxel Volume of a piece stamped back, drawn a moment longer:
/// how many seconds are left.
struct Lingering(f32);

impl Component for Lingering {}

/// Keeps piece look `look` where its body lay, its body at `position`,
/// turned `rotation`, for [`LINGER`] seconds.
fn linger(world: &mut World, look: Entity, position: Vec3, rotation: Quat, middle: Vec3) {
    world.remove::<voxear_scene::Parent>(look);
    if let Some(place) = world.get_mut::<Transform>(look) {
        (place.position, place.rotation) = (position - rotation * middle, rotation);
    }
    world.insert(look, Lingering(LINGER));
}

/// What felled piece `entity` is: none for an Obj that is not one.
pub fn piece(world: &World, entity: Entity) -> Option<FelledPiece> {
    let body = world.get::<VoxelPieceBody>(entity)?;
    let place = world.get::<Transform>(entity)?.position;
    Some(FelledPiece::of(Some(entity), place, &body.piece, body.fall == PieceFall::Resting))
}

/// Where a piece tips over its stump, in metres from its box's least
/// corner: the edge of its lowest logs the way it falls, at their foot.
pub(crate) fn stump_edge(piece: &VoxelPiece, toward: Vec3) -> Vec3 {
    let logs: Vec<Vec3> = piece
        .voxels
        .iter()
        .filter(|(_, place)| piece.is_wood(*place))
        .map(|(c, _)| Vec3::new(f32::from(c[0]), f32::from(c[1]), f32::from(c[2])) + 0.5)
        .collect();
    let lowest = logs.iter().map(|c| c.y).fold(f32::MAX, f32::min);
    let foot: Vec<Vec3> = logs.into_iter().filter(|c| c.y <= lowest + 1.0).collect();
    let middle = foot.iter().fold(Vec3::ZERO, |sum, c| sum + *c) / foot.len().max(1) as f32;
    let reach = foot.iter().map(|c| (*c - middle).dot(toward)).fold(0.0, f32::max);
    Vec3::new(middle.x, lowest - 0.5, middle.z) * piece.voxel + toward * (reach + 0.5) * piece.voxel
}

/// Presses the leaves of piece `entity` against the ground where it lies:
/// those under the ground, and those a little over it, squashed down into
/// a layer on it, its voxels made again. The ground is its volume's own, as
/// made.
fn crush_leaves(world: &mut World, entity: Entity) {
    let Some(body) = world.get::<VoxelPieceBody>(entity).cloned() else { return };
    let Some((position, rotation)) = world.get::<Transform>(entity).map(|t| (t.position, t.rotation)) else { return };
    let Some(volume) = world.get::<VoxelVolume>(body.volume).cloned() else { return };
    let corner = world.get::<voxear_scene::WorldTransform>(body.volume).map(|t| t.0.w_axis.truncate());
    let Some(corner) = corner.or_else(|| world.get::<Transform>(body.volume).map(|t| t.position)) else { return };
    // At its pose as it goes over the network, so every machine presses the same leaves.
    let pose = crate::voxel_sync::PiecePose::of(position - corner, rotation);
    let (depth, to) = (volume.felling.press_depth, volume.felling.press_to);
    let Some(pressed) = pressed(&volume, &body.piece, pose, body.middle, depth, to) else { return };
    let pressed = Arc::new(pressed);
    let roughness = world.get::<VoxelVolume>(body.look).map_or(0.8, |look| look.roughness);
    world.insert(body.look, piece_volume(&pressed, roughness));
    if let Some(kept) = world.get_mut::<VoxelPieceBody>(entity) {
        kept.piece = pressed.clone();
    }
    let hint = crate::voxel_sync::Hint::Pressed { piece: entity, pose, before: body.piece, after: pressed, depth, to };
    crate::voxel_sync::hint(world, hint);
}

/// Piece `piece` of `volume` with its leaves pressed against the ground
/// where it lies at `pose` (its Obj's place `middle` metres from its box's
/// least corner): those less than `depth` metres over the ground squashed
/// down to `to` of their height over it, those under it brought up onto
/// it. None where none moved. The ground is the volume's own, as made.
pub(crate) fn pressed(
    volume: &VoxelVolume,
    piece: &VoxelPiece,
    pose: crate::voxel_sync::PiecePose,
    middle: Vec3,
    depth: f32,
    to: f32,
) -> Option<VoxelPiece> {
    let v = piece.voxel;
    let pose = pose.matrix(middle);
    let back = pose.inverse();
    let mut grounds: std::collections::HashMap<(i32, i32), f32> = std::collections::HashMap::new();
    let mut ground_at = |p: Vec3| {
        let key = ((p.x / (v * 4.0)).floor() as i32, (p.z / (v * 4.0)).floor() as i32);
        *grounds
            .entry(key)
            .or_insert_with(|| voxear_render::voxel_ground_at(volume, p.x, p.z).map_or(f32::MIN, |(h, _)| h))
    };
    let mut cells: std::collections::BTreeMap<[u16; 3], u8> = piece.voxels.iter().copied().collect();
    let mut moved = 0;
    for (c, place) in &piece.voxels {
        if piece.is_wood(*place) {
            continue;
        }
        let p = pose.transform_point3((Vec3::new(f32::from(c[0]), f32::from(c[1]), f32::from(c[2])) + 0.5) * v);
        let ground = ground_at(p);
        let over = p.y - ground;
        if over >= depth {
            continue;
        }
        let pressed = ground + over.max(0.0) * to + v * 0.5;
        if (pressed - p.y).abs() < v * 0.5 {
            continue;
        }
        let into = back.transform_point3(Vec3::new(p.x, pressed, p.z)) / v;
        cells.remove(c);
        moved += 1;
        let inside = into.cmpge(Vec3::ZERO).all() && (0..3).all(|a| (into[a] as u32) < piece.size[a]);
        if inside {
            let cell = into.floor().to_array().map(|a| a as u16);
            cells.entry(cell).or_insert(*place);
        }
    }
    (moved > 0).then(|| VoxelPiece { voxels: cells.into_iter().collect(), ..piece.clone() })
}

/// Stamps felled piece `entity` into its volume where it lies now, whether
/// at rest or not, and takes its Obj away: whether it was a piece.
pub fn stamp_piece(world: &mut World, entity: Entity) -> bool {
    let Some(body) = world.get::<VoxelPieceBody>(entity).cloned() else { return false };
    let Some((position, rotation)) = world.get::<Transform>(entity).map(|t| (t.position, t.rotation)) else {
        return false;
    };
    stamp_back(world, entity, &body, position, rotation);
    world.despawn(entity);
    linger(world, body.look, position, rotation, body.middle);
    true
}

/// Takes felled piece `entity` away: whether it was a piece.
pub fn remove_piece(world: &mut World, entity: Entity) -> bool {
    let Some(look) = world.get::<VoxelPieceBody>(entity).map(|body| body.look) else { return false };
    world.despawn(look);
    world.despawn(entity);
    true
}

/// Stamps piece `entity` back into its volume where it lies, its Obj at
/// `position`, turned `rotation`: at that pose to a millimetre, as it goes
/// over the network, so every machine stamps the same voxels.
fn stamp_back(world: &mut World, entity: Entity, body: &VoxelPieceBody, position: Vec3, rotation: Quat) {
    let Some(corner) = world.get::<Transform>(body.volume).map(|t| t.position) else { return };
    let corner =
        world.get::<voxear_scene::WorldTransform>(body.volume).map_or(corner, |placed| placed.0.w_axis.truncate());
    let Some(volume) = world.get::<VoxelVolume>(body.volume).cloned() else { return };
    // From metres of the piece's box to metres from the volume's corner.
    let placed = crate::voxel_sync::PiecePose::of(position - corner, rotation);
    let pose = placed.matrix(body.middle);
    let mut changes = (*volume.changes).clone();
    voxear_render::voxel_stamp(&volume, &mut changes, &body.piece, pose);
    let changes = Arc::new(changes);
    let what = crate::voxel_sync::HintWhat::Stamp { piece: entity, pose: placed, shape: body.piece.clone() };
    crate::voxel_sync::hint_change(world, body.volume, &volume, &changes, what);
    if let Some(volume) = world.get_mut::<VoxelVolume>(body.volume) {
        volume.changes = changes;
    }
}

/// How long since each endless volume's cut grass last grew a step, in
/// seconds.
#[derive(Default)]
struct CutClocks(std::collections::HashMap<Entity, f32>);

/// How tall the tallest of `volume`'s grass and cover grows, in its voxels.
fn tallest(volume: &VoxelVolume) -> f32 {
    let grass = volume.ground.map_or(0.0, |ground| if ground.grass > 0.0 { ground.grass_height } else { 0.0 });
    let tall = volume.cover.iter().map(|cover| cover.height).fold(grass, f32::max);
    tall * volume.voxels_per_metre.clamp(1, voxear_render::MOST_VOXELS_A_METRE) as f32
}

/// Grows the cut grass, cover and crops of every endless volume back by
/// `dt` seconds' worth, from the stubble a cut left to as tall as they grow
/// over the volume's `regrow` seconds, where it has any.
pub fn tend_cuts(world: &mut World, dt: f32) {
    // A player's machine in a session has its cut grass grow as the server's does, from what it sends.
    if crate::net::is_client(world) {
        return;
    }
    let growing: Vec<(Entity, f32, f32)> = world
        .query_ref::<(Entity, &VoxelVolume)>()
        .into_iter()
        .filter(|(_, volume)| volume.endless && volume.regrow > 0.0 && volume.changes.any_cut())
        .map(|(entity, volume)| (entity, volume.regrow, tallest(volume)))
        .collect();
    let mut clocks = world.remove_resource::<CutClocks>().unwrap_or_default();
    clocks.0.retain(|entity, _| growing.iter().any(|(e, ..)| e == entity));
    for (entity, regrow, tall) in growing {
        let clock = clocks.0.entry(entity).or_default();
        *clock += dt;
        if *clock < regrow / GROW_STEPS {
            continue;
        }
        *clock = 0.0;
        let grow = (tall / GROW_STEPS).ceil().clamp(1.0, 255.0) as u8;
        let tallest = tall.ceil().clamp(1.0, 255.0) as u8;
        let Some(volume) = world.get::<VoxelVolume>(entity).cloned() else { continue };
        let mut changes = (*volume.changes).clone();
        if changes.tend_cuts(grow, tallest) {
            let changes = Arc::new(changes);
            let what = crate::voxel_sync::HintWhat::Tend { grow, tallest };
            crate::voxel_sync::hint_change(world, entity, &volume, &changes, what);
            if let Some(volume) = world.get_mut::<VoxelVolume>(entity) {
                volume.changes = changes;
            }
        }
    }
    world.insert_resource(clocks);
}

/// A piece as a box model of its voxels' cubes, one bone, in boxes of at
/// most the largest grid a side, its origin at `middle` metres from its
/// box's least corner.
pub fn piece_model(piece: &VoxelPiece, middle: Vec3) -> voxear_render::BoxModel {
    use voxear_render::{BoxModel, LARGEST_GRID, Voxels};
    let per = 1.0 / piece.voxel;
    let mut model = BoxModel { pixels_per_block: per, palette: piece.palette.clone(), ..BoxModel::default() };
    let bone = model.add_bone("Piece", None, Vec3::ZERO);
    let side = LARGEST_GRID as usize;
    let parts = piece.size.map(|a| (a as usize).div_ceil(side).max(1));
    let mut grids: Vec<Option<(Voxels, [u32; 3])>> = vec![None; parts[0] * parts[1] * parts[2]];
    for (c, place) in &piece.voxels {
        let part = [0, 1, 2].map(|a| usize::from(c[a]) / side);
        let index = part[0] + parts[0] * (part[1] + parts[1] * part[2]);
        let size = [0, 1, 2].map(|a| (piece.size[a] as usize - part[a] * side).min(side) as u32);
        let (voxels, _) = grids[index].get_or_insert_with(|| (Voxels::filled(size, 0), size));
        let local = [0, 1, 2].map(|a| (usize::from(c[a]) - part[a] * side) as i32);
        voxels.set(size, local, *place);
    }
    for (index, grid) in grids.into_iter().enumerate() {
        let Some((voxels, size)) = grid else { continue };
        let part = [index % parts[0], (index / parts[0]) % parts[1], index / (parts[0] * parts[1])];
        let from = Vec3::new(part[0] as f32, part[1] as f32, part[2] as f32) * side as f32 - middle * per;
        model.add_box(bone, from, size, [0, 0]).voxels = Some(voxels);
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pieces_model_is_its_voxels_round_its_middle_and_its_volume_holds_them_where_they_were() {
        let piece = VoxelPiece {
            low: voxear_core::math::IVec3::ZERO,
            size: [2, 300, 1],
            voxels: vec![([0, 0, 0], 1), ([1, 299, 0], 2)],
            palette: vec![[100, 70, 50, 255], [70, 120, 40, 255]],
            wood: vec![true, false],
            voxel: 1.0 / 16.0,
            mass: 1.0,
        };
        let model = piece_model(&piece, Vec3::new(0.0, 1.0, 0.0));
        // Taller than the largest grid: in two boxes, one over the other.
        let boxes: Vec<_> = model.boxes().map(|(_, _, b)| (b.from, b.size)).collect();
        assert_eq!(boxes.len(), 2, "{boxes:?}");
        assert!(boxes.iter().any(|(from, _)| from.y == -16.0), "the first a metre under its middle: {boxes:?}");
        assert!(!model.mesh().indices.is_empty());
        // As a volume of its own, each voxel where it was, and nothing between.
        let (packed, _) = piece_volume(&piece, 0.8).build();
        assert!(packed.get([0, 0, 0]) != 0 && packed.get([1, 299, 0]) != 0, "its voxels");
        assert_eq!(packed.get([1, 0, 0]), 0, "nothing where it has none");
    }
}
