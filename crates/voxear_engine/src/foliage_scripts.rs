//! How plants move, as scripts reach it: `Foliage` in Voxear.Core reads and
//! sets the game's `voxear_render::FoliageMotion` number by number, and reads
//! the wind plants feel now and what the renderer drew of them last frame
//! (`voxear_render::PlantCounts`), through the one call set here.

use voxear_ecs::World;
use voxear_render::{FoliageMotion, MAX_LODS, PlantCounts, weather::Weather};

/// Sets what answers `Foliage` in scripts.
pub(crate) fn register() {
    voxear_scripting::set_foliage_call(call);
}

/// `Foliage`'s number `which`, as `voxear_scripting::FoliageCall` numbers
/// them, set to `value` first where one is given and the number can be set.
fn call(world: &mut World, which: i32, value: Option<f32>) -> Option<f32> {
    let now = FoliageMotion::of(world);
    if let Some(value) = value {
        let set = match which {
            0 => FoliageMotion { wind: value, ..now },
            1 => FoliageMotion { bend: value, ..now },
            2 => FoliageMotion { interaction: value >= 0.5, ..now },
            3 => FoliageMotion { push: value, ..now },
            4 => FoliageMotion { spring: value, ..now },
            22 => FoliageMotion { shadow_budget: value.max(0.0) as u32, ..now },
            _ => return None,
        };
        world.insert_resource(set.bounded());
    }
    let motion = FoliageMotion::of(world).bounded();
    let wind = || voxear_render::plants_wind(world, Weather::in_world(world), motion);
    Some(match which {
        0 => motion.wind,
        1 => motion.bend,
        2 => f32::from(u8::from(motion.interaction)),
        3 => motion.push,
        4 => motion.spring,
        5 => wind().direction[0],
        6 => wind().direction[1],
        7 => wind().strength,
        22 => motion.shadow_budget as f32,
        8.. => {
            let counts = world.resource::<PlantCounts>().copied().unwrap_or_default();
            match which {
                8 => counts.foliages as f32,
                9 => counts.plants as f32,
                10 => counts.sent as f32,
                11 => counts.drawn() as f32,
                12 => counts.impostors as f32,
                13 => counts.shadow_draws as f32,
                14 => counts.capacity as f32,
                15 => counts.gather_ms,
                16.. if ((which - 16) as usize) < MAX_LODS => counts.lods[(which - 16) as usize] as f32,
                _ => return None,
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_read_and_set_how_plants_move_number_by_number() {
        let mut world = World::new();
        world.insert_resource(FoliageMotion::default());
        assert_eq!(call(&mut world, 0, None), Some(0.5));
        assert_eq!(call(&mut world, 1, Some(9.0)), Some(FoliageMotion::MOST_BEND), "kept within bounds");
        assert_eq!(call(&mut world, 2, Some(0.0)), Some(0.0));
        assert!(!FoliageMotion::of(&world).interaction);
        assert_eq!(call(&mut world, 7, Some(3.0)), None, "the wind now is read, not set");
        assert_eq!(call(&mut world, 7, None), Some(0.5), "the fair day's");
        assert_eq!(call(&mut world, 5, None), Some(1.0), "blowing along x");
        assert_eq!(call(&mut world, 22, Some(1500.0)), Some(1500.0), "the plants that cast shadows");
        assert_eq!(FoliageMotion::of(&world).shadow_budget, 1500);
        assert_eq!(call(&mut world, 99, None), None);
        // What the renderer drew last frame, read and never set; nothing before it has drawn.
        assert_eq!(call(&mut world, 11, None), Some(0.0));
        let lods = [5, 3, 1, 0, 0, 0];
        world.insert_resource(PlantCounts { plants: 900, sent: 400, lods, impostors: 2, ..PlantCounts::default() });
        assert_eq!(call(&mut world, 9, Some(1.0)), None, "counts are read, not set");
        assert_eq!(call(&mut world, 9, None), Some(900.0));
        assert_eq!((call(&mut world, 10, None), call(&mut world, 11, None)), (Some(400.0), Some(9.0)));
        assert_eq!((call(&mut world, 17, None), call(&mut world, 12, None)), (Some(3.0), Some(2.0)));
        assert_eq!(call(&mut world, 16 + MAX_LODS as i32 + 1, None), None);
    }
}
