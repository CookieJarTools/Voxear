//! Held axes: a body or a character frozen along Z stays in its play plane
//! however it is pushed, and a body frozen about X and Y only turns about Z.

use glam::{Quat, Vec3};
use voxear_ecs::World;
use voxear_physics::Axes;
use voxear_physics::scene::{CharacterController, Collider, ColliderShape, PhysicsScene, Rigidbody, hold_rotation};
use voxear_scene::Transform;

const FRAME: f32 = 1.0 / 60.0;

fn world_with_ground() -> World {
    let mut world = World::new();
    voxear_scene::register_obj_components(&mut world);
    let ground = world.spawn((Transform::from_position(Vec3::new(0.0, -0.5, 0.0)),));
    world.insert(ground, Collider { size: [100.0, 1.0, 100.0], ..Collider::default() });
    world
}

fn in_plane() -> Rigidbody {
    Rigidbody { freeze_position: Axes::Z, freeze_rotation: Axes::new(true, true, false), ..Rigidbody::default() }
}

#[test]
fn a_body_pushed_off_its_plane_stays_on_it_and_only_turns_in_it() {
    let mut world = world_with_ground();
    let crate_ = world.spawn((Transform::from_position(Vec3::new(0.0, 3.0, 2.0)),));
    world.insert(crate_, Collider::default());
    world.insert(crate_, in_plane());
    // A free ball thrown at it slantwise, toward the camera and across.
    let ball = world.spawn((Transform::from_position(Vec3::new(-4.0, 3.2, -1.0)),));
    world.insert(ball, Collider { shape: ColliderShape::Sphere, radius: 0.4, ..Collider::default() });
    world.insert(ball, Rigidbody { mass: 5.0, gravity: false, ..Rigidbody::default() });
    let mut physics = PhysicsScene::new();
    physics.step(&mut world, FRAME);

    let (body, thrown) = (physics.body(crate_).unwrap(), physics.body(ball).unwrap());
    physics.world_mut().set_velocity(thrown, Vec3::new(12.0, 0.0, 9.0), Vec3::ZERO);
    // Pushed straight off its plane, and spun about every axis.
    physics.world_mut().set_velocity(body, Vec3::new(1.0, 2.0, 6.0), Vec3::new(5.0, 4.0, 3.0));
    let mut turned_in_plane = false;
    for _ in 0..240 {
        physics.step(&mut world, FRAME);
        let placed = world.get::<Transform>(crate_).unwrap();
        assert!((placed.position.z - 2.0).abs() < 1e-4, "held on its plane: {}", placed.position);
        let (axis, angle) = placed.rotation.to_axis_angle();
        assert!(angle < 1e-3 || axis.z.abs() > 0.9999, "turned only about Z: {axis} by {angle}");
        turned_in_plane |= angle > 0.1;
    }
    assert!(turned_in_plane, "spun about Z all the same");
    let placed = world.get::<Transform>(crate_).unwrap().position;
    assert!(placed.x > 1.0 && placed.y < 1.0, "moved and fell in its plane: {placed}");
    let (linear, angular) = physics.world().velocity(body);
    assert!(linear.z.abs() < 1e-5 && angular.x.abs() < 1e-5 && angular.y.abs() < 1e-5, "{linear} {angular}");
}

#[test]
fn a_body_frozen_in_turning_stays_turned_as_it_was() {
    let mut world = world_with_ground();
    let tilted = Quat::from_rotation_y(0.4);
    let mut placed = Transform::from_position(Vec3::new(0.0, 2.0, 0.0));
    placed.rotation = tilted;
    let block = world.spawn((placed,));
    world.insert(block, Collider::default());
    world.insert(block, Rigidbody { freeze_rotation: Axes::ALL, ..Rigidbody::default() });
    let mut physics = PhysicsScene::new();
    physics.step(&mut world, FRAME);
    let body = physics.body(block).unwrap();
    physics.world_mut().set_velocity(body, Vec3::ZERO, Vec3::new(3.0, 3.0, 3.0));
    // Pushed off centre, as a blow on its corner would.
    physics
        .world_mut()
        .push(body, voxear_physics::Push::Impulse(Vec3::new(4.0, 0.0, 0.0), Some(Vec3::new(0.0, 2.5, 0.4))));
    for _ in 0..120 {
        physics.step(&mut world, FRAME);
    }
    let placed = world.get::<Transform>(block).unwrap();
    assert!(placed.rotation.angle_between(tilted) < 1e-3, "still turned as it was: {:?}", placed.rotation);
    assert!(placed.position.x > 0.5, "moved all the same: {}", placed.position);
}

#[test]
fn a_character_frozen_along_z_walks_only_in_its_plane() {
    let mut world = world_with_ground();
    // A wall slanted across its way, which would slide it toward the camera.
    let mut slant = Transform::from_position(Vec3::new(3.0, 1.0, 0.0));
    slant.rotation = Quat::from_rotation_y(0.6);
    let wall = world.spawn((slant,));
    world.insert(wall, Collider { size: [0.5, 2.0, 8.0], ..Collider::default() });
    let walker = world.spawn((Transform::from_position(Vec3::new(0.0, 0.05, 1.5)),));
    world.insert(
        walker,
        CharacterController {
            freeze_position: Axes::Z,
            freeze_rotation: Axes::new(true, false, true),
            ..CharacterController::default()
        },
    );
    let mut physics = PhysicsScene::new();
    physics.step(&mut world, FRAME);
    physics.shove_character(walker, Vec3::new(0.0, 0.0, -8.0));
    for frame in 0..120 {
        if frame == 30 {
            // A script tips it over and turns it to face back: the tip is taken back, the turn kept.
            world.get_mut::<Transform>(walker).unwrap().rotation =
                Quat::from_rotation_y(3.0) * Quat::from_rotation_x(0.5);
        }
        physics.move_character(&mut world, walker, Vec3::new(3.0, -2.0, 2.0), FRAME);
        let at = world.get::<Transform>(walker).unwrap().position;
        assert!((at.z - 1.5).abs() < 1e-4, "held on its plane: {at}");
    }
    let placed = world.get::<Transform>(walker).unwrap();
    assert!(placed.position.x > 1.0, "walked along its plane: {}", placed.position);
    assert!(placed.rotation.angle_between(Quat::from_rotation_y(3.0)) < 1e-3, "{:?}", placed.rotation);
}

#[test]
fn a_held_rotation_keeps_only_its_free_axes() {
    let from = Quat::from_rotation_z(0.3);
    let turned = Quat::from_rotation_z(1.1) * Quat::from_rotation_x(0.7);
    let kept = hold_rotation(turned * from, from, Axes::new(true, true, false));
    assert!(kept.angle_between(Quat::from_rotation_z(1.1) * from) < 1e-4, "{kept:?}");
    assert!(hold_rotation(turned, from, Axes::ALL).angle_between(from) < 1e-5);
    assert_eq!(hold_rotation(turned, from, Axes::NONE), turned);
    let spun = hold_rotation(Quat::from_rotation_x(0.4) * Quat::from_rotation_y(0.9), Quat::IDENTITY, Axes::X);
    let (axis, _) = spun.to_axis_angle();
    assert!(axis.x.abs() < 1e-4 || spun.angle_between(Quat::IDENTITY) < 1e-4, "no turn about X left: {axis}");
}
