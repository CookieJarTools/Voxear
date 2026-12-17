//! Motion matching's search for crowds on the GPU: what it finds against
//! the CPU's search on the same databases, a crowd of Motion Matchers
//! searching on it playing the clips their twins searching on the CPU play,
//! and, run by hand, what the frame's matching costs the CPU with each.
//! Skips itself where there is no GPU.

use std::sync::Arc;
use std::time::Instant;

use voxear_core::math::{Quat, Vec3};
use voxear_ecs::{Entity, World};
use voxear_engine::animation::{
    MotionDatabase, MotionMatcher, MotionMatcherState, SearchOn,
    crowd_search::{self, laid_out, ranked},
    match_motion,
};
use voxear_render::{
    Bone, BonePose, CLIP_RATE, Clip, ModelAnimation, ModelRenderer, MotionQuery, Renderer, RendererSettings, Skeleton,
};
use voxear_scene::Transform;

const DT: f32 = 1.0 / 60.0;

fn renderer() -> Option<Renderer> {
    Renderer::new_offscreen(64, 64, &RendererSettings::default())
        .map_err(|error| eprintln!("skipping: no GPU: {error:#}"))
        .ok()
}

/// A frame's bones: the root at `root`, the hips over it, each leg's hip,
/// knee and ankle, the ankles at `feet` from the hips, and the spine.
fn frame(root: Vec3, feet: [Vec3; 2]) -> [BonePose; 9] {
    let at = |translation| BonePose { translation, ..BonePose::default() };
    let leg = |side: f32, foot: Vec3| {
        let hip = Vec3::new(0.1 * side, -0.05, 0.0);
        let knee = Vec3::new(0.0, -0.4, 0.1);
        [at(hip), at(knee), at(foot - hip - knee)]
    };
    let [l, r] = [leg(1.0, feet[0]), leg(-1.0, feet[1])];
    [at(root), at(Vec3::new(0.0, 0.8, 0.0)), l[0], l[1], l[2], r[0], r[1], r[2], at(Vec3::new(0.0, 0.3, 0.0))]
}

/// A loop a second long, the root moving at `velocity` and swaying aside
/// with each step, so its frames differ along it, the feet swinging.
fn clip(name: &str, velocity: Vec3) -> Clip {
    let frames = 61;
    let swing = velocity.normalize_or_zero() * 0.1 * velocity.length().sqrt();
    let aside = Vec3::new(velocity.z, 0.0, -velocity.x).normalize_or_zero() * 0.03;
    let poses = (0..frames)
        .flat_map(|f| {
            let t = f as f32 / CLIP_RATE;
            let turn = std::f32::consts::TAU * t;
            let stride = swing * turn.sin();
            let root = velocity * t + aside * (turn * 2.0).sin();
            frame(root, [Vec3::new(0.1, -0.75, 0.0) + stride, Vec3::new(-0.1, -0.75, 0.0) - stride])
        })
        .collect();
    Clip { name: name.into(), frames, poses, glow: Vec::new(), shapes: Vec::new() }
}

fn walker(clips: Vec<Clip>) -> Arc<ModelAnimation> {
    let rest = BonePose::default();
    let bone = |name: &str, parent| Bone { name: name.into(), parent, rest };
    let skeleton = Skeleton {
        bones: vec![
            bone("root", None),
            bone("hips", Some(0)),
            bone("thigh.L", Some(1)),
            bone("shin.L", Some(2)),
            bone("foot.L", Some(3)),
            bone("thigh.R", Some(1)),
            bone("shin.R", Some(5)),
            bone("foot.R", Some(6)),
            bone("spine", Some(1)),
        ],
    };
    Arc::new(ModelAnimation { skeleton, skins: Vec::new(), clips })
}

/// A set of loops as a crowd's character might move with: standing, and
/// eight ways at a walk, a jog and a run.
fn crowd_model() -> Arc<ModelAnimation> {
    let mut clips = vec![clip("Stand", Vec3::ZERO)];
    for way in 0..8 {
        let turn = Quat::from_rotation_y(way as f32 * std::f32::consts::FRAC_PI_4);
        for (pace, speed) in [("Walk", 1.3), ("Jog", 2.8), ("Run", 4.6)] {
            clips.push(clip(&format!("{pace}{way}"), turn * Vec3::Z * speed));
        }
    }
    walker(clips)
}

/// Fewer loops, another database beside the first.
fn small_model() -> Arc<ModelAnimation> {
    walker(vec![
        clip("Stand", Vec3::ZERO),
        clip("Walk", Vec3::Z * 1.4),
        clip("Back", Vec3::NEG_Z * 1.1),
        clip("Aside", Vec3::X * 1.2),
    ])
}

/// A number from 0 to 1, the same each run.
fn noise(seed: &mut u64) -> f32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 40) as f32 / (1u64 << 24) as f32
}

#[test]
fn the_gpu_search_finds_what_the_cpu_search_finds() {
    let Some(mut renderer) = renderer() else { return };
    let databases =
        [MotionDatabase::build(&crowd_model(), &[]).unwrap(), MotionDatabase::build(&small_model(), &[]).unwrap()];
    for (key, database) in databases.iter().enumerate() {
        let (features, runs) = laid_out(database);
        renderer.add_motion_database(key as u64 + 1, &features, &runs).unwrap();
    }
    let mut seed = 7;
    let asked: Vec<(usize, MotionQuery)> = (0..4000)
        .map(|at| {
            let velocity = Vec3::new(noise(&mut seed) * 10.0 - 5.0, 0.0, noise(&mut seed) * 10.0 - 5.0);
            let which = at % 2;
            (which, MotionQuery { database: which as u64 + 1, features: databases[which].query(velocity) })
        })
        .collect();
    let queries: Vec<MotionQuery> = asked.iter().map(|(_, query)| *query).collect();
    assert!(renderer.search_motion(7, &queries).unwrap(), "the GPU takes the search");
    renderer.wait_motion_search().unwrap();
    let found = renderer.motion_found().unwrap();
    assert_eq!(found.len(), 1, "one search out, one answer");
    let found = &found[0];
    assert_eq!((found.id, found.len()), (7, asked.len()));
    let near = |a: f32, b: f32| (a - b).abs() <= 1e-4 * a.abs().max(1.0);
    let (mut same_best, mut ties) = (0, 0);
    for (at, (which, query)) in asked.iter().enumerate() {
        let database = &databases[*which];
        let cpu = database.search(&query.features);
        let gpu = ranked(database, found.costs(at).expect("its database is known"));
        assert_eq!(cpu.len(), gpu.len(), "every clip that moves, and only those");
        for (rank, ((cpu_run, cpu_cost), (gpu_run, gpu_cost))) in cpu.iter().zip(&gpu).enumerate() {
            assert!(
                near(*cpu_cost, *gpu_cost),
                "query {at}, rank {rank}: {cpu_cost} on the CPU, {gpu_cost} on the GPU"
            );
            // Clips may change places only where they match all but equally.
            if cpu_run != gpu_run {
                let cpu_of_gpu = cpu.iter().find(|(run, _)| run == gpu_run).unwrap().1;
                assert!(near(*cpu_cost, cpu_of_gpu), "query {at}: run {gpu_run} ranked {rank} on the GPU, {cpu:?}");
            }
        }
        match cpu[0].0 == gpu[0].0 {
            true => same_best += 1,
            false => ties += 1,
        }
    }
    println!("{same_best} queries found the same best clip, {ties} a tie; {:?} ms on the GPU", found.gpu_ms);
    assert!(same_best >= asked.len() * 99 / 100, "the GPU picks the CPU's best clip: {same_best} of {}", asked.len());
}

/// `count` characters with `model`, side by side, each a Motion Matcher
/// searching on `on`.
fn crowd(world: &mut World, model: &Arc<ModelAnimation>, count: usize, on: SearchOn, row: f32) -> Vec<Entity> {
    (0..count)
        .map(|at| {
            let matcher = MotionMatcher { search_on: on, ..MotionMatcher::default() };
            let model = ModelRenderer { animation: Some(model.clone()), ..ModelRenderer::new(Vec::new()) };
            let place = Transform::from_position(Vec3::new(at as f32 * 2.0, 0.0, row));
            world.spawn((place, matcher, model))
        })
        .collect()
}

/// The velocity character `at` wants at `time`: a pace and a way of its
/// own, each changing now and then.
fn wanted(at: usize, time: f32) -> Vec3 {
    let leg = (time / 1.0).floor();
    let way = at as f32 * 0.7 + leg * 1.3;
    let speed = 1.0 + ((at as f32 * 0.37 + leg * 0.61).sin() * 0.5 + 0.5) * 3.5;
    Quat::from_rotation_y(way) * Vec3::Z * speed
}

/// Moves each of `crowd` on a frame at the velocity it wants at `time`.
fn walk(world: &mut World, crowd: &[Entity], time: f32, ats: impl Fn(usize) -> usize) {
    for (index, &entity) in crowd.iter().enumerate() {
        let velocity = wanted(ats(index), time);
        world.get_mut::<MotionMatcher>(entity).unwrap().wanted_velocity = Some(velocity);
        world.get_mut::<Transform>(entity).unwrap().position += velocity * DT;
    }
}

/// A frame of matching as the game has it: the GPU's answers taken, the
/// Motion Matchers moved on, their searches asked of it.
fn match_frame(world: &mut World, renderer: &mut Renderer) {
    crowd_search::take(world, Some(renderer));
    match_motion(world, DT);
    crowd_search::send(world, Some(renderer));
}

#[test]
fn a_crowd_searching_on_the_gpu_plays_the_clips_its_twins_searching_on_the_cpu_play() {
    let Some(mut renderer) = renderer() else { return };
    let model = crowd_model();
    let mut world = World::new();
    let on_cpu = crowd(&mut world, &model, 60, SearchOn::Cpu, 0.0);
    let on_gpu = crowd(&mut world, &model, 60, SearchOn::Gpu, 10.0);
    let mut compared = 0;
    let [mut asked, mut on_cpu_too] = [0, 0];
    for frame in 0..240 {
        let time = frame as f32 * DT;
        walk(&mut world, &on_cpu, time, |at| at);
        walk(&mut world, &on_gpu, time, |at| at);
        match_frame(&mut world, &mut renderer);
        // Answered a frame later, as a GPU searching beside the frames does.
        renderer.wait_motion_search().unwrap();
        let stats = crowd_search::stats(&world);
        asked += stats.asked;
        on_cpu_too += stats.on_cpu;
        // Late in each leg, the clips have faded to what each search found.
        if frame % 60 != 50 || frame < 60 {
            continue;
        }
        for (&cpu, &gpu) in on_cpu.iter().zip(&on_gpu) {
            let [cpu, gpu] = [cpu, gpu].map(|entity| world.get::<MotionMatcherState>(entity).unwrap().playing());
            assert_eq!(cpu[0].0, gpu[0].0, "the same clip plays most: {cpu:?} against {gpu:?}");
            for (name, weight) in &cpu {
                let other = gpu.iter().find(|(n, _)| n == name).map_or(0.0, |(_, w)| *w);
                assert!((weight - other).abs() < 0.05, "{name} at {weight} on the CPU, {other} on the GPU");
            }
            compared += 1;
        }
    }
    assert_eq!(compared, 60 * 3);
    let searched = |crowd: &[Entity]| {
        crowd.iter().filter(|&&e| world.get::<MotionMatcherState>(e).unwrap().searched_on_gpu()).count()
    };
    assert_eq!((searched(&on_cpu), searched(&on_gpu)), (0, 60), "each searches where it was set to");
    let stats = crowd_search::stats(&world);
    assert!(stats.gpu && asked > 0 && on_cpu_too == 0, "asked {asked}, {on_cpu_too} on the CPU: {stats:?}");
    assert_eq!(stats.databases, 1, "one database for the model's clips, uploaded once");
}

#[test]
fn with_no_gpu_auto_and_gpu_search_on_the_cpu_at_once() {
    let model = crowd_model();
    let mut world = World::new();
    let crowd = crowd(&mut world, &model, 80, SearchOn::Gpu, 0.0);
    for frame in 0..30 {
        walk(&mut world, &crowd, frame as f32 * DT, |at| at);
        crowd_search::take(&mut world, None);
        match_motion(&mut world, DT);
        crowd_search::send(&mut world, None);
    }
    let states: Vec<&MotionMatcherState> = crowd.iter().map(|&e| world.get::<MotionMatcherState>(e).unwrap()).collect();
    assert!(states.iter().all(|state| !state.searched_on_gpu() && !state.playing().is_empty()));
    assert_eq!(crowd_search::stats(&world).asked, 0);
}

/// Each frame's matching for `count` characters searching on `on`: the mean
/// and the most CPU time of 60 frames, after 60 to settle, in milliseconds,
/// and the GPU's time for the last search. The crowd searches all on one
/// frame of every six, so the least frame would have no search in it.
fn matching_time(renderer: &mut Renderer, count: usize, on: SearchOn) -> (f32, f32, f32) {
    let model = crowd_model();
    let mut world = World::new();
    let crowd = crowd(&mut world, &model, count, on, 0.0);
    let mut times = Vec::new();
    for frame in 0..120 {
        let time = frame as f32 * DT;
        walk(&mut world, &crowd, time, |at| at);
        let started = Instant::now();
        match_frame(&mut world, renderer);
        let took = started.elapsed().as_secs_f32() * 1000.0;
        if frame >= 60 {
            times.push(took);
        }
        // A frame's time passes on the GPU, as the game's frame would take it.
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mean = times.iter().sum::<f32>() / times.len() as f32;
    let most = times.iter().copied().fold(0.0, f32::max);
    (mean, most, crowd_search::stats(&world).gpu_ms)
}

/// The search's own CPU time a frame, averaged: each Motion Matcher
/// searching every 0.1 s, as many a frame as that makes, on the CPU; the
/// least of 60 rounds.
fn searching_time(count: usize) -> f32 {
    let database = MotionDatabase::build(&crowd_model(), &[]).unwrap();
    let per_frame = (count as f32 * DT / 0.1).ceil() as usize;
    let mut least = f32::MAX;
    for round in 0..60 {
        let started = Instant::now();
        for at in 0..per_frame {
            let query = database.query(wanted(at, round as f32));
            std::hint::black_box(database.search(&query));
        }
        least = least.min(started.elapsed().as_secs_f32() * 1000.0);
    }
    least
}

#[test]
#[ignore = "a measure, run by hand: cargo test --test crowd_search -- --ignored --nocapture"]
fn matching_costs_the_cpu_less_with_the_search_on_the_gpu() {
    let Some(mut renderer) = renderer() else { return };
    println!("beside the frames: {}", renderer.motion_search_beside());
    println!(
        "characters | CPU search a frame | matching, CPU search (mean, most) | matching, GPU search | GPU dispatch"
    );
    for count in [100, 1000, 5000] {
        let search = searching_time(count);
        let (cpu_mean, cpu_most, _) = matching_time(&mut renderer, count, SearchOn::Cpu);
        let (gpu_mean, gpu_most, gpu_ms) = matching_time(&mut renderer, count, SearchOn::Gpu);
        println!(
            "{count} | {search:.3} ms | {cpu_mean:.3} ms, {cpu_most:.3} ms | {gpu_mean:.3} ms, {gpu_most:.3} ms | {gpu_ms:.3} ms"
        );
    }
}
