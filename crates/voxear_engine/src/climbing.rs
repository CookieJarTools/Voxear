//! Characters climbing ladders, vines, ropes and chains in worlds of
//! blocks. Before each physics step, every Character Controller is told
//! whether it holds something it climbs: a climbable block where it
//! stands, at its feet or its middle, or one it is against within reach.
//! Its moves then climb (see `CharacterController::climbing`). Nav Agents
//! and Block Mobs climb by their ways instead, and hold nothing here.

use voxear_core::math::Vec3;
use voxear_ecs::{Entity, World};
use voxear_physics::scene::{CharacterController, PhysicsScene};
use voxear_scene::{Destroying, Transform, WorldTransform};
use voxear_terrain::blocks::{BlockFaces, BlockWorld, block::BlockShape, chunk::BlockId};

/// How far past its side a character reaches for a ladder, in metres.
const REACH: f32 = 0.15;

/// Whether a block is climbed: one marked so, or a vine, a rope or a chain.
pub fn is_climbed(faces: &[BlockFaces], id: BlockId) -> bool {
    let kind = faces.get(usize::from(id));
    kind.is_some_and(|kind| {
        kind.climbable || matches!(kind.shape, BlockShape::Vine | BlockShape::Rope | BlockShape::Chain)
    })
}

/// Tells physics which characters hold something they climb now.
pub fn hold(world: &World, physics: &mut PhysicsScene) {
    let worlds: Vec<(Vec3, &BlockWorld)> = world
        .query_ref::<(Entity, &BlockWorld, &Transform)>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(_, blocks, _)| (0..blocks.faces.len()).any(|id| is_climbed(&blocks.faces, id as BlockId)))
        .map(|(entity, blocks, local)| (voxear_terrain::corner(local, world.get::<WorldTransform>(entity)), blocks))
        .collect();
    let walkers = world
        .query_ref::<(Entity, &CharacterController)>()
        .without::<Destroying>()
        .without::<crate::nav_agent::NavAgent>()
        .without::<crate::block_mob::BlockMob>();
    for (entity, controller) in walkers {
        let holding = controller.climbs && !worlds.is_empty() && {
            let feet = world.get::<WorldTransform>(entity).map_or_else(
                || world.get::<Transform>(entity).map_or(Vec3::ZERO, |local| local.position),
                |placed| placed.0.w_axis.truncate(),
            );
            let reach = controller.radius + REACH;
            let mut points = vec![feet + Vec3::Y * 0.1, feet + Vec3::Y * controller.height * 0.5];
            for side in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
                points.push(feet + Vec3::Y * controller.height * 0.5 + side * reach);
                points.push(feet + Vec3::Y * 0.1 + side * reach);
            }
            worlds.iter().any(|(corner, blocks)| {
                points.iter().any(|point| {
                    let (_, id) = blocks.block_at((*point - *corner).to_array());
                    is_climbed(&blocks.faces, id)
                })
            })
        };
        physics.hold_character(entity, holding);
    }
}
