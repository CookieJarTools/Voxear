//! Filling Smoke: each Smoke's grid is filled out from its Obj, nearest
//! first, to the cells round those already filled, as far as its budget, as
//! a smoke grenade's cloud fills a room and pours out through its door.
//! Rising costs more than spreading, so a cloud in the open lies low and
//! wide, and the cost wanders a little from place to place, so its edge
//! bulges out in lobes rather than following a circle. A cell is not filled
//! where a collider stands in it, or where one stands between it and the
//! cell it was reached from, so the smoke goes round walls, however thin,
//! and round crates where they lie as it fills. Triggers, characters and
//! the smoke's own Obj, as a grenade's, do not stop it. In the editor, where
//! physics does not run, the colliders are made for the fill.
//!
//! A Smoke starts as its Obj appears, or with Play On Start off, when a
//! script plays it (`SmokeCue`), as a grenade's fuse does. In play, a cloud
//! stays where it was filled however its Obj moves after, as a rolling
//! canister's does; in the editor it follows its Obj.
//!
//! The wind leans it: steps downwind cost less, so it reaches further that
//! way. In play the wind carries it on (`SmokeFill::drift`), and it is filled
//! again from a cell it reached nearer where it has been carried, so it goes
//! round walls and out through doors rather than through them. It is filled
//! again too when what it filled changes: a few of its cells and the solid
//! ones beside them are looked at again each tick (`SmokeWatch`), so a door
//! opening lets it through and a wall falling lets it pour on.

use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

use voxear_core::math::{IVec3, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_physics::scene::{CharacterController, PhysicsScene};
use voxear_render::{SMOKE_GRID, Smoke, SmokeCue, SmokeFill, SmokeHoles, level_air, smoke_origin};
use voxear_scene::{Destroying, Transform, WorldTransform};

/// How many cells a tick fills in play, of all the Smokes being filled:
/// about a millisecond's worth, so a grenade going off does not stall a
/// frame. A whole Smoke takes a few ticks.
const CELLS_A_TICK: usize = 1500;

/// How many of the clouds' watched cells are looked at again each tick, of
/// all of them: a cloud of a few thousand cells is looked over in a second
/// or so.
const WATCH_A_TICK: usize = 192;

/// How long a cloud in play is left before it may be filled again, in
/// seconds, however fast the wind or its walls change.
const REFILL_AFTER: f32 = 0.15;

/// How long a cloud a wall holds back from where the wind carries it is
/// left before it tries again, in seconds, in case a way has opened.
const HELD_REFILL_AFTER: f32 = 1.0;

/// Fills every Smoke not yet filled, or filled for other settings or
/// another place, at `now`, the renderer's time. One filled before keeps
/// its start, so changing it does not set it spreading again. In play the
/// fills go on over a few ticks, the cloud showing once filled; in the
/// editor each is filled at once.
pub fn fill_smokes(world: &mut World, now: f64) {
    let then = world.resource::<SmokeClock>().map_or(now, |clock| clock.0);
    world.insert_resource(SmokeClock(now));
    for holes in world.query::<&mut SmokeHoles>() {
        holes.forget_filled(now as f32);
    }
    let playing = world.resource::<PhysicsScene>().is_some();
    let waiting = waiting(world);
    if waiting.is_empty() && !playing {
        return;
    }
    for (entity, ..) in &waiting {
        world.remove::<SmokeCue>(*entity);
    }
    // In play, the physics that runs; in the editor, colliders made for the fill.
    let made = (!playing).then(|| {
        let mut scene = PhysicsScene::new();
        scene.ready(world);
        scene
    });
    if playing {
        carry(world, ((now - then) as f32).clamp(0.0, 0.25), now as f32);
    }
    let Some(physics) = world.resource::<PhysicsScene>().or(made.as_ref()) else { return };
    let begun: Vec<(Entity, Option<SmokeFilling>)> = waiting
        .into_iter()
        .map(|(entity, smoke, middle, timing)| {
            let Some((started, ends)) = timing else { return (entity, None) };
            let fill = Filling::new(world, physics, &smoke, middle, Some(entity), lean(world, &smoke));
            let started = started.unwrap_or(now as f32);
            (entity, Some(SmokeFilling { smoke, middle, started, ends, fill, carried: None }))
        })
        .collect();
    let mut filling: Vec<(Entity, SmokeFilling)> = Vec::new();
    for (entity, begun) in begun {
        world.remove::<SmokeFilling>(entity);
        match begun {
            Some(begun) => filling.push((entity, begun)),
            None => drop(world.remove::<SmokeFill>(entity)),
        }
    }
    // Those begun on earlier ticks go on.
    let going: Vec<Entity> = world.query_ref::<(Entity, &SmokeFilling)>().into_iter().map(|(e, _)| e).collect();
    for entity in going {
        if let Some(going) = world.remove::<SmokeFilling>(entity) {
            filling.push((entity, going));
        }
    }
    let mut left = if playing { CELLS_A_TICK } else { usize::MAX };
    let Some(physics) = world.resource::<PhysicsScene>().or(made.as_ref()) else { return };
    let mut done = Vec::new();
    let mut still = Vec::new();
    for (entity, mut going) in filling {
        let before = going.fill.filled;
        let finished = left > 0 && going.fill.advance(world, physics, left);
        left = left.saturating_sub(going.fill.filled - before);
        if finished { done.push((entity, going)) } else { still.push((entity, going)) }
    }
    for (entity, going) in still {
        world.insert(entity, going);
    }
    for (entity, SmokeFilling { smoke, middle, started, ends, fill, carried }) in done {
        if !world.has::<Smoke>(entity) {
            continue;
        }
        let origin = fill.origin;
        // Filled again where the wind has carried it, it is drawn as far on still as it has gone since, and as the
        // whole cells it moved left over. One a wall held back is drawn where it was filled, against the wall.
        let was = world.get::<SmokeWatch>(entity).map(|watch| watch.carried);
        let (drift, held) = match carried.zip(was) {
            Some(((moved, then), was)) => {
                let short = then - moved;
                let held = short.length() > fill.cell * 0.75;
                (if held { Vec3::ZERO } else { (was - then) + short.clamp_length_max(fill.cell * 0.5) }, held)
            }
            None => (Vec3::ZERO, false),
        };
        if playing {
            let cells = fill.watched();
            let filled = now as f32;
            world.insert(entity, SmokeWatch { cells, next: 0, changed: false, filled, carried: drift, held });
        }
        let (cells, inside, steps) = fill.cells();
        let (cells, inside, filled_for) = (Arc::from(cells), Arc::from(inside), (smoke, middle));
        world.insert(entity, SmokeFill { cells, inside, steps, origin, filled_for, started, ends, drift });
    }
}

/// How far `smoke` leans downwind as it fills: a share less a step costs
/// along the level's wind, by how fast the wind carries it, at most a half.
fn lean(world: &World, smoke: &Smoke) -> Vec3 {
    let air = level_air(world) * smoke.wind.clamp(0.0, 1.0);
    let speed = air.length();
    if speed < 1e-3 { Vec3::ZERO } else { air / speed * (speed * 0.1).min(0.5) }
}

/// What the engine keeps of a cloud filled in play, to know when to fill it
/// again: each cell it filled, and each solid cell beside them, with whether
/// it was solid; the next of them to look at again; whether one has changed;
/// when it was filled; how far the wind has carried it since; and whether a
/// wall held it back last time, so it is drawn where it was filled rather
/// than carried into the wall.
struct SmokeWatch {
    cells: Vec<(u32, bool)>,
    next: usize,
    changed: bool,
    filled: f32,
    carried: Vec3,
    held: bool,
}

impl Component for SmokeWatch {}

/// Carries every cloud in play on by the wind for `dt` seconds, looks at a
/// few of the clouds' cells again, and starts filling again those carried
/// half a cell or more, or whose cells have changed, at `now`.
fn carry(world: &mut World, dt: f32, now: f32) {
    let air = level_air(world);
    // Still carried while it is being filled again, from where it was then.
    for (smoke, fill, watch) in world.query::<(&Smoke, &mut SmokeFill, &mut SmokeWatch)>() {
        let by = air * smoke.wind.clamp(0.0, 1.0) * dt;
        watch.carried += by;
        if !watch.held {
            fill.drift += by;
        }
    }
    let Some(physics) = world.resource::<PhysicsScene>() else { return };
    // Looked at again, a few cells of each in turn.
    let mut looked: Vec<(Entity, usize, bool)> = Vec::new();
    let mut left = WATCH_A_TICK;
    let watched = world.query_ref::<(Entity, &SmokeFill, &SmokeWatch)>();
    for (entity, fill, watch) in watched.without::<SmokeFilling>() {
        if left == 0 || watch.changed || watch.cells.is_empty() {
            continue;
        }
        let cell = fill.filled_for.0.cell.max(0.05);
        let count = left.min(watch.cells.len());
        let changed = (0..count).any(|k| {
            let (at, solid) = watch.cells[(watch.next + k) % watch.cells.len()];
            let n = SMOKE_GRID as u32;
            let c = Vec3::new((at % n) as f32, ((at / n) % n) as f32, (at / (n * n)) as f32);
            let found = physics.overlap_sphere(fill.origin + (c + 0.5) * cell, cell * 0.45, u32::MAX, false);
            found.into_iter().any(|other| stops(world, other, Some(entity))) != solid
        });
        left -= count;
        looked.push((entity, count, changed));
    }
    for (entity, count, changed) in looked {
        if let Some(watch) = world.get_mut::<SmokeWatch>(entity) {
            watch.next = (watch.next + count) % watch.cells.len().max(1);
            watch.changed |= changed;
        }
    }
    // Filled again from where it has been carried, or for its changed walls.
    let due: Vec<(Entity, Smoke, SmokeFill, Vec3)> = world
        .query_ref::<(Entity, &Smoke, &SmokeFill, &SmokeWatch)>()
        .without::<SmokeFilling>()
        .without::<SmokeCue>()
        .into_iter()
        .filter(|(_, _, fill, watch)| {
            let carried = watch.carried.length() >= fill.filled_for.0.cell.max(0.05) * 0.5;
            let after = if watch.held { HELD_REFILL_AFTER } else { REFILL_AFTER };
            now - watch.filled >= after && (carried || watch.changed)
        })
        .map(|(entity, smoke, fill, watch)| (entity, *smoke, fill.clone(), watch.carried))
        .collect();
    // Filled before play had its physics, as on its first frame: filled again once, to be watched.
    let unwatched = world.query_ref::<(Entity, &Smoke, &SmokeFill)>();
    let unwatched = unwatched.without::<SmokeWatch>().without::<SmokeFilling>().without::<SmokeCue>();
    let unwatched: Vec<(Entity, Smoke, SmokeFill, Vec3)> =
        unwatched.into_iter().map(|(entity, smoke, fill)| (entity, *smoke, fill.clone(), Vec3::ZERO)).collect();
    for (entity, smoke, fill, carried) in due.into_iter().chain(unwatched) {
        let Some(physics) = world.resource::<PhysicsScene>() else { return };
        let moved = carried_to(&fill, carried);
        let (was, middle) = (fill.filled_for.0, fill.filled_for.1 + moved);
        let filling = Filling::new(world, physics, &was, middle, Some(entity), lean(world, &smoke));
        let (started, ends) = (fill.started, fill.ends);
        let carried = Some((moved, carried));
        let going = SmokeFilling { smoke: was, middle, started, ends, fill: filling, carried };
        world.insert(entity, going);
    }
}

/// How far a cloud's middle moves on, filled again where the wind has
/// `carried` it: by whole cells, level, to the cell it filled nearest where it has been
/// carried, so it is never filled again from past a wall.
fn carried_to(fill: &SmokeFill, carried: Vec3) -> Vec3 {
    let cell = fill.filled_for.0.cell.max(0.05);
    let n = SMOKE_GRID as i32;
    let middle = IVec3::splat(n / 2);
    let steps = (Vec3::new(carried.x, 0.0, carried.z) / cell).round().as_ivec3();
    let wanted = (middle + steps).clamp(IVec3::ZERO, IVec3::splat(n - 1));
    let at_cell = |at: usize| IVec3::new(at as i32 % n, (at as i32 / n) % n, at as i32 / (n * n));
    let nearest = (0..fill.cells.len())
        .filter(|&at| fill.cells[at] != 0)
        .map(at_cell)
        .min_by_key(|c| ((*c - wanted).length_squared(), (*c - middle).length_squared()));
    nearest.map_or(Vec3::ZERO, |c| (c - middle).as_vec3() * cell)
}

/// A Smoke being filled in play, over a few ticks: what for, its timing,
/// and how far the fill has got.
struct SmokeFilling {
    smoke: Smoke,
    middle: Vec3,
    started: f32,
    ends: Option<f32>,
    fill: Filling,
    /// Filled again in play where the wind has carried it: its middle moved
    /// on this far from the fill it follows, which had been carried so far.
    carried: Option<(Vec3, Vec3)>,
}

impl Component for SmokeFilling {}

/// When a Smoke filled again starts, if it keeps an earlier start, and when
/// it was told to disperse; `None` for one to take away.
type Timing = Option<(Option<f32>, Option<f32>)>;

/// The Smokes to fill, or to take away: each one's settings, middle, and
/// timing.
fn waiting(world: &World) -> Vec<(Entity, Smoke, Vec3, Timing)> {
    let playing = world.resource::<PhysicsScene>().is_some();
    let query = world.query_ref::<(
        Entity,
        &Smoke,
        &Transform,
        Option<&WorldTransform>,
        (Option<&SmokeFill>, Option<&SmokeFilling>),
        Option<&SmokeCue>,
    )>();
    query
        .without::<Destroying>()
        .into_iter()
        .filter_map(|(entity, smoke, transform, at, (fill, filling), cue)| {
            let here = at.map_or(transform.position, |w| w.0.w_axis.truncate());
            if let Some(cue) = cue {
                return Some((entity, *smoke, here, Some((Some(cue.at), None))));
            }
            // What it was last filled, or is being filled, for, and when it started and was told to disperse.
            let had = filling
                .map(|f| (f.smoke, f.middle, f.started, f.ends))
                .or(fill.map(|f| (f.filled_for.0, f.filled_for.1, f.started, f.ends)));
            let Some((was, was_at, started, ends)) = had else {
                return smoke.play_on_start.then_some((entity, *smoke, here, Some((None, None))));
            };
            // Filled as its Obj appeared, and since told not to start so: gone until played.
            if was.play_on_start && !smoke.play_on_start {
                return Some((entity, *smoke, here, None));
            }
            let middle = if playing { was_at } else { here };
            if (was, was_at) == (*smoke, middle) {
                return None;
            }
            // A change to when it spreads, lasts or disperses starts it again, to be seen; any other keeps its start.
            let timed = |s: &Smoke| (s.spread, s.lasts, s.fade);
            let started = (timed(&was) == timed(smoke)).then_some(started);
            Some((entity, *smoke, middle, Some((started, ends))))
        })
        .collect()
}

/// Moves every Smoke's cells, filled or filling, and its holes by `by`, as
/// the world's origin moves everything (see `crate::origin`): its cells are
/// kept, not filled again for a smoke that seems to have moved.
pub(crate) fn shift(world: &mut World, by: Vec3, others: &std::collections::HashSet<Entity>) {
    for (entity, filling) in world.query::<(Entity, &mut SmokeFilling)>() {
        if others.contains(&entity) {
            continue;
        }
        filling.middle += by;
        filling.fill.origin += by;
    }
    for (entity, fill) in world.query::<(Entity, &mut SmokeFill)>() {
        if others.contains(&entity) {
            continue;
        }
        fill.origin += by;
        fill.filled_for.1 += by;
    }
    for (entity, holes) in world.query::<(Entity, &mut SmokeHoles)>() {
        if others.contains(&entity) {
            continue;
        }
        for shot in &mut holes.shots {
            shot.from += by;
            shot.to += by;
        }
        for blast in &mut holes.blasts {
            blast.centre += by;
        }
    }
}

/// A Smoke's cells filled out from `middle`, nearest first, stepping to the
/// 26 cells round each, straight or across, so it spreads as a low, lumpy
/// dome until walls bend it: for each cell, 0 where it does not reach, or 1
/// more than how far it is along the way it came, in half cells; how deep
/// inside the smoke each lies (`SmokeFill::inside`); and the farthest. `own`
/// is the smoke's Obj, whose collider does not stop it.
pub fn fill(
    world: &World,
    physics: &PhysicsScene,
    smoke: &Smoke,
    middle: Vec3,
    own: Option<Entity>,
) -> (Vec<u8>, Vec<u8>, u8) {
    let mut filling = Filling::new(world, physics, smoke, middle, own, lean(world, smoke));
    filling.advance(world, physics, usize::MAX);
    filling.cells()
}

/// A fill under way (see `fill`): the cells filled so far, how far each
/// cell is, in quarter cells, along the shortest way found so far, whether
/// something stands in it once asked (0 not yet, 1 free, 2 blocked), and
/// the cells to go on from.
struct Filling {
    cells: Vec<u8>,
    far: Vec<u16>,
    blocked: Vec<u8>,
    queue: BinaryHeap<Reverse<(u16, [i32; 3])>>,
    filled: usize,
    budget: usize,
    farthest: u16,
    origin: Vec3,
    cell: f32,
    own: Option<Entity>,
    seed: u32,
    /// Which way and how far it leans downwind (see `lean`).
    lean: Vec3,
}

/// How far the cost of a step wanders either side of its usual, and over how
/// many metres, so the cloud's edge bulges out in lobes.
const LUMPS: f32 = 0.45;
const LUMP_SIZE: f32 = 1.8;

/// Fewer filled cells than this round a filled cell, of the 26, and it is part
/// of a thin finger, let go once filled.
const THIN: usize = 7;

/// What a step to each of the 26 cells round a cell costs, in quarter cells:
/// as long as it is, its rise counted 1.4 times, so a cloud in the open lies
/// about that much wider than it is tall.
const STEP_COSTS: [u16; 26] = {
    let mut costs = [0; 26];
    let mut i = 0;
    while i < 26 {
        let way = AROUND[i];
        let up = if way.y > 0 { 196 } else { 100 };
        // Four times the length, in hundredths squared: x² + (RISE y)² + z².
        let squared = (way.x * way.x * 100 + way.y * way.y * up + way.z * way.z * 100) as u32 * 16;
        let mut root = 0;
        while (root + 1) * (root + 1) * 100 <= squared {
            root += 1;
        }
        // Rounded to the nearer.
        if (2 * root + 1) * (2 * root + 1) * 25 <= squared {
            root += 1;
        }
        costs[i] = root as u16;
        i += 1;
    }
    costs
};

/// Whether `entity`'s collider stops smoke filling: any but a character's
/// and the smoke's own Obj's.
fn stops(world: &World, entity: Entity, own: Option<Entity>) -> bool {
    Some(entity) != own && !world.has::<CharacterController>(entity)
}

/// How much dearer a step from cell `c` is for how near the grid's sides it
/// is: 1 in the middle, rising steeply over the outer few cells.
fn edging(c: IVec3) -> f32 {
    let half = SMOKE_GRID as f32 * 0.5;
    let out = ((c.as_vec3() + 0.5 - half).abs() / half).max_element();
    let t = ((out - 0.65) / 0.3).clamp(0.0, 1.0);
    1.0 + 6.0 * t * t * (3.0 - 2.0 * t)
}

/// Smooth noise about 0, from -1 to 1, `LUMP_SIZE` metres across, the same
/// for a `seed` wherever the grid lies.
fn lumps(at: Vec3, seed: u32) -> f32 {
    let p = at / LUMP_SIZE;
    let base = p.floor();
    let f = p - base;
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let corner = |dx: i32, dy: i32, dz: i32| {
        let c = base.as_ivec3() + IVec3::new(dx, dy, dz);
        let mut h = (c.x as u32).wrapping_mul(0x8da6b343)
            ^ (c.y as u32).wrapping_mul(0xd8163841)
            ^ (c.z as u32).wrapping_mul(0xcb1ab31f)
            ^ seed.wrapping_mul(0x9e3779b9);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1e995);
        h ^= h >> 15;
        (h & 0xFFFF) as f32 / 32767.5 - 1.0
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), f.x);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), f.x);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), f.x);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), f.x);
    lerp(lerp(x00, x10, f.y), lerp(x01, x11, f.y), f.z)
}

fn index(c: IVec3) -> usize {
    let n = SMOKE_GRID as i32;
    ((c.z * n + c.y) * n + c.x) as usize
}

impl Filling {
    fn new(
        world: &World,
        physics: &PhysicsScene,
        smoke: &Smoke,
        middle: Vec3,
        own: Option<Entity>,
        lean: Vec3,
    ) -> Self {
        let cell = smoke.cell.max(0.05);
        let size = SMOKE_GRID * SMOKE_GRID * SMOKE_GRID;
        let mut filling = Self {
            cells: vec![0; size],
            far: vec![u16::MAX; size],
            blocked: vec![0; size],
            queue: BinaryHeap::new(),
            filled: 0,
            budget: smoke.budget(),
            farthest: 0,
            origin: smoke_origin(middle, cell),
            cell,
            own,
            seed: smoke.seed,
            lean,
        };
        // From the middle, or where it is set down in something, as a canister resting on the ground is, the
        // nearest free cell it can see, above first: never one past a wall it lies against.
        let n = SMOKE_GRID as i32;
        let mut near: Vec<IVec3> =
            (0..125).map(|k| IVec3::splat(n / 2) + IVec3::new(k % 5 - 2, (k / 5) % 5 - 2, k / 25 - 2)).collect();
        let away = |c: &IVec3| (filling.centre(*c).distance(middle) / cell * 64.0) as i32;
        near.sort_by_key(|c| (away(c), -c.y));
        let start = near
            .into_iter()
            .find(|&c| !filling.solid(world, physics, c) && filling.clear(world, physics, middle, filling.centre(c)));
        if let Some(start) = start {
            filling.far[index(start)] = 0;
            filling.queue.push(Reverse((0, start.to_array())));
        }
        filling
    }

    fn centre(&self, c: IVec3) -> Vec3 {
        self.origin + (c.as_vec3() + 0.5) * self.cell
    }

    fn solid(&self, world: &World, physics: &PhysicsScene, c: IVec3) -> bool {
        let found = physics.overlap_sphere(self.centre(c), self.cell * 0.45, u32::MAX, false);
        found.into_iter().any(|entity| stops(world, entity, self.own))
    }

    /// Whether nothing that stops smoke stands between `a` and `b`.
    fn clear(&self, world: &World, physics: &PhysicsScene, a: Vec3, b: Vec3) -> bool {
        let distance = a.distance(b);
        distance < 1e-4
            || physics.raycast(a, b - a, distance, u32::MAX, false).is_none_or(|hit| !stops(world, hit.obj, self.own))
    }

    /// Fills as many as `most` more cells: whether it is done.
    fn advance(&mut self, world: &World, physics: &PhysicsScene, most: usize) -> bool {
        let n = SMOKE_GRID as i32;
        let mut more = 0;
        while let Some(Reverse((distance, at))) = self.queue.pop() {
            let from = IVec3::from_array(at);
            if self.cells[index(from)] != 0 || distance > self.far[index(from)] {
                continue;
            }
            if self.filled >= self.budget {
                self.queue.clear();
                break;
            }
            if more >= most {
                self.queue.push(Reverse((distance, at)));
                return false;
            }
            let halves = (distance / 2).min(253);
            self.cells[index(from)] = (halves + 1) as u8;
            self.farthest = self.farthest.max(halves);
            self.filled += 1;
            more += 1;
            // Whether the floor stands in the cell under it, so the smoke can be laid down onto it once filled.
            let under = from - IVec3::Y;
            if under.y >= 0 && self.blocked[index(under)] == 0 {
                self.blocked[index(under)] = if self.solid(world, physics, under) { 2 } else { 1 };
            }
            // Dearer here, cheaper there, so the cloud's edge bulges out in lobes; and dearer close to the grid's
            // sides, so it rounds off before them rather than being cut straight along them.
            let lumpy = (1.0 + LUMPS * lumps(self.centre(from), self.seed)) * edging(from);
            for (way, cost) in AROUND.into_iter().zip(STEP_COSTS) {
                let to = from + way;
                if to.cmplt(IVec3::ZERO).any()
                    || to.cmpge(IVec3::splat(n)).any()
                    || self.cells[index(to)] != 0
                    || self.blocked[index(to)] == 2
                {
                    continue;
                }
                // Cheaper downwind, dearer upwind, so it leans with the wind.
                let leaning = 1.0 - self.lean.dot(way.as_vec3().normalize());
                let next = distance + (f32::from(cost) * lumpy * leaning).round().max(1.0) as u16;
                if next >= self.far[index(to)] {
                    continue;
                }
                if self.blocked[index(to)] == 0 {
                    self.blocked[index(to)] = if self.solid(world, physics, to) { 2 } else { 1 };
                }
                if self.blocked[index(to)] == 2 {
                    continue;
                }
                if !self.clear(world, physics, self.centre(from), self.centre(to)) {
                    continue;
                }
                self.far[index(to)] = next;
                self.queue.push(Reverse((next, to.to_array())));
            }
        }
        true
    }

    /// Each cell it filled, free, and each beside them found solid, as
    /// indices into the grid, to look at again (`SmokeWatch`).
    fn watched(&self) -> Vec<(u32, bool)> {
        let filled = (0..self.cells.len()).filter(|&at| self.cells[at] != 0).map(|at| (at as u32, false));
        let solid = (0..self.blocked.len()).filter(|&at| self.blocked[at] == 2).map(|at| (at as u32, true));
        filled.chain(solid).collect()
    }

    /// The cells filled, how deep inside the smoke each lies, and the
    /// farthest, 0 when none could be. Each filled cell over the floor
    /// reaches one cell down into it, as far out as itself, so the smoke lies
    /// on the floor rather than half a cell above it; what is inside the
    /// floor is hidden behind it.
    fn cells(mut self) -> (Vec<u8>, Vec<u8>, u8) {
        let steps = if self.filled == 0 { 0 } else { self.farthest.max(1) as u8 };
        let n = SMOKE_GRID as i32;
        // Thin fingers, a cell or so across, where the lumps opened a cheap way out, are let go: drawn, they show as
        // rods sticking out of the cloud.
        let at_cell = |at: usize| IVec3::new(at as i32 % n, (at as i32 / n) % n, at as i32 / (n * n));
        let thin: Vec<usize> = (0..self.cells.len())
            .filter(|&at| self.cells[at] != 0)
            .filter(|&at| {
                let c = at_cell(at);
                let round = AROUND.iter().map(|&way| c + way).filter(|&to| {
                    to.cmpge(IVec3::ZERO).all() && to.cmplt(IVec3::splat(n)).all() && self.cells[index(to)] != 0
                });
                round.count() < THIN
            })
            .collect();
        for at in thin {
            self.cells[at] = 0;
        }
        for at in 0..self.cells.len() {
            let c = IVec3::new(at as i32 % n, (at as i32 / n) % n, at as i32 / (n * n));
            let under = c - IVec3::Y;
            if self.cells[at] != 0 && under.y >= 0 && self.blocked[index(under)] == 2 && self.cells[index(under)] == 0 {
                self.cells[index(under)] = self.cells[at];
            }
        }
        let inside = depths(&self.cells, &self.blocked);
        (self.cells, inside, steps)
    }
}

/// How deep inside the smoke each filled cell of `cells` lies, from 1 at its
/// edge to 255 at its deepest, and 0 for the cells it does not fill: how far
/// it is from the nearest cell found free of colliders, or past the grid's
/// sides, by way of filled cells only. Walls, the floor and the cells never
/// looked at are no edge, so the smoke thins only towards open air and stays
/// thick against walls and down to the floor.
fn depths(cells: &[u8], blocked: &[u8]) -> Vec<u8> {
    let n = SMOKE_GRID as i32;
    let at_cell = |at: usize| IVec3::new(at as i32 % n, (at as i32 / n) % n, at as i32 / (n * n));
    let outside = |c: IVec3| c.cmplt(IVec3::ZERO).any() || c.cmpge(IVec3::splat(n)).any();
    // How far each is, in tenths of a cell: open air nothing, the rest as far as found so far.
    let mut far: Vec<u16> =
        (0..cells.len()).map(|at| if cells[at] == 0 && blocked[at] == 1 { 0 } else { u16::MAX }).collect();
    // Twice over the grid, once each way, each cell from those round it already passed.
    for backward in [false, true] {
        for k in 0..cells.len() {
            let at = if backward { cells.len() - 1 - k } else { k };
            if cells[at] == 0 {
                continue;
            }
            let c = at_cell(at);
            for way in AROUND {
                let before = (way.z, way.y, way.x) < (0, 0, 0);
                if before == backward {
                    continue;
                }
                let to = c + way;
                // Unfilled cells are open air, 0, or never passed through.
                let there = if outside(to) { 0 } else { far[index(to)] };
                if there == u16::MAX {
                    continue;
                }
                let length = match way.abs().element_sum() {
                    1 => 10,
                    2 => 14,
                    _ => 17,
                };
                far[at] = far[at].min(there + length);
            }
        }
    }
    // Against the deepest, so a small smoke thins as far in, for its size, as a big one.
    let deepest = (0..cells.len()).filter(|&at| cells[at] != 0 && far[at] != u16::MAX).map(|at| far[at]).max();
    (0..cells.len())
        .map(|at| match (cells[at], deepest) {
            (0, _) => 0,
            (_, Some(deepest)) if far[at] != u16::MAX => {
                1 + (254.0 * f32::from(far[at].min(deepest)) / f32::from(deepest.max(1))).round() as u8
            }
            _ => 255,
        })
        .collect()
}

/// The 26 cells round a cell.
const AROUND: [IVec3; 26] = {
    let mut ways = [IVec3::ZERO; 26];
    let mut i = 0;
    let mut k = 0;
    while k < 27 {
        let way = IVec3::new(k % 3 - 1, (k / 3) % 3 - 1, k / 9 - 1);
        if k != 13 {
            ways[i] = way;
            i += 1;
        }
        k += 1;
    }
    ways
};

/// Sets what answers `Smokes` and `Smoke` in scripts.
pub(crate) fn register() {
    voxear_scripting::set_smoke_actions(act);
    voxear_scripting::set_smoke_values(values);
}

// What `values` reads or writes, as `NativeSmoke` in Voxear.Core numbers them.
const HAS: i32 = 0;
const ADD: i32 = 1;
const REMOVE: i32 = 2;
const PLAY: i32 = 3;
const DISPERSE: i32 = 4;
const PLAYING: i32 = 5;
const SIZE: i32 = 6;
const CELL: i32 = 7;
const DENSITY: i32 = 8;
const COLOR: i32 = 9;
const SPREAD: i32 = 10;
const LASTS: i32 = 11;
const FADE: i32 = 12;
const SEED: i32 = 13;
const PLAY_ON_START: i32 = 14;
const SOFTNESS: i32 = 15;
const WISPS: i32 = 16;
const BILLOWS: i32 = 17;
const SELF_SHADOW: i32 = 18;
const WIND: i32 = 19;

/// Reads value `what` of `entity`'s Smoke, or with `written`, writes it:
/// `None` when it has none, or is gone.
fn values(world: &mut World, entity: Entity, what: i32, written: Option<[f32; 4]>) -> Option<[f32; 4]> {
    if !world.is_alive(entity) {
        return None;
    }
    let now = now(world);
    let number = |n: f32| [n, 0.0, 0.0, 0.0];
    let flag = |on: bool| number(f32::from(u8::from(on)));
    match (what, written) {
        (HAS, None) => return Some(flag(world.has::<Smoke>(entity))),
        (ADD, Some(_)) => {
            if !world.has::<Smoke>(entity) {
                world.insert(entity, Smoke::default());
            }
            return Some([0.0; 4]);
        }
        (REMOVE, Some(_)) => {
            world.remove::<SmokeFill>(entity);
            world.remove::<SmokeCue>(entity);
            world.remove::<SmokeFilling>(entity);
            world.remove::<SmokeWatch>(entity);
            world.remove::<SmokeHoles>(entity);
            return world.remove::<Smoke>(entity).map(|_| [0.0; 4]);
        }
        _ => {}
    }
    let smoke = *world.get::<Smoke>(entity)?;
    match (what, written) {
        // Over again from where its Obj is now.
        (PLAY, Some(_)) => drop(world.insert(entity, SmokeCue { at: now })),
        (DISPERSE, Some(_)) => {
            let fill = world.get_mut::<SmokeFill>(entity)?;
            fill.ends = fill.ends.or(Some(now));
        }
        (PLAYING, None) => {
            let fill = world.get::<SmokeFill>(entity).filter(|fill| fill.dispersed(&smoke, now) < 1.0);
            return Some(flag(fill.is_some() || world.has::<SmokeCue>(entity) || world.has::<SmokeFilling>(entity)));
        }
        (_, None) => {
            return Some(match what {
                SIZE => number(smoke.size),
                CELL => number(smoke.cell),
                DENSITY => number(smoke.density),
                COLOR => {
                    let [r, g, b] = crate::content::srgb(smoke.color);
                    [r, g, b, 1.0]
                }
                SPREAD => number(smoke.spread),
                LASTS => number(smoke.lasts),
                FADE => number(smoke.fade),
                SEED => number(smoke.seed as f32),
                PLAY_ON_START => flag(smoke.play_on_start),
                SOFTNESS => number(smoke.softness),
                WISPS => number(smoke.wisps),
                BILLOWS => number(smoke.billows),
                SELF_SHADOW => number(smoke.self_shadow),
                WIND => number(smoke.wind),
                _ => return None,
            });
        }
        (_, Some([x, y, z, _])) => {
            let smoke = world.get_mut::<Smoke>(entity)?;
            match what {
                SIZE => smoke.size = x.clamp(0.1, 30.0),
                CELL => smoke.cell = x.clamp(0.1, 2.0),
                DENSITY => smoke.density = x.max(0.0),
                COLOR => smoke.color = crate::content::linear([x, y, z].map(|c| c.clamp(0.0, 1.0))),
                SPREAD => smoke.spread = x.max(0.0),
                LASTS => smoke.lasts = x.max(0.0),
                FADE => smoke.fade = x.max(0.0),
                SEED => smoke.seed = x.max(0.0) as u32,
                PLAY_ON_START => smoke.play_on_start = x != 0.0,
                SOFTNESS => smoke.softness = x.clamp(0.0, 1.0),
                WISPS => smoke.wisps = x.clamp(0.0, 1.0),
                BILLOWS => smoke.billows = x.clamp(0.0, 1.0),
                SELF_SHADOW => smoke.self_shadow = x.clamp(0.0, 1.0),
                WIND => smoke.wind = x.clamp(0.0, 1.0),
                _ => return None,
            }
        }
    }
    Some(written.unwrap_or_default())
}

/// A script's shot (0: from, to), blast (1: centre, radius) or asking
/// through smoke (2: from, to), which gives back how much shows.
fn act(world: &mut World, what: i32, v: [f32; 7]) -> f32 {
    let (a, b) = (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5]));
    match what {
        0 => f32::from(u8::from(shoot(world, a, b))),
        1 => {
            blast(world, a, v[3]);
            1.0
        }
        _ => see_through(world, a, b),
    }
}

/// The engine's time, as the last tick had it, which shots and blasts are
/// dated by.
struct SmokeClock(f64);

fn now(world: &World) -> f32 {
    world.resource::<SmokeClock>().map_or(0.0, |clock| clock.0 as f32)
}

/// Each filled smoke's grid, as its first corner and far corner, and its
/// cell size.
fn grids(world: &World) -> Vec<(Entity, Vec3, Vec3, f32)> {
    let query = world.query_ref::<(Entity, &SmokeFill)>();
    query
        .without::<Destroying>()
        .into_iter()
        .map(|(entity, fill)| {
            let cell = fill.filled_for.0.cell.max(0.05);
            (entity, fill.origin, fill.origin + Vec3::splat(cell * SMOKE_GRID as f32), cell)
        })
        .collect()
}

/// How far along the line from `from` to `to`, from 0 to 1, it is inside the
/// box from `low` to `high`.
fn inside(from: Vec3, to: Vec3, low: Vec3, high: Vec3) -> Option<(f32, f32)> {
    let way = to - from;
    let a = (low - from) / way;
    let b = (high - from) / way;
    let enter = a.min(b).max_element().max(0.0);
    let leave = a.max(b).min_element().min(1.0);
    (enter < leave).then_some((enter, leave))
}

/// A shot from `from` to `to`, as a bullet's: a hole along it through every
/// smoke it passes through, filling back in over a second or so. Whether it
/// passed through any.
pub fn shoot(world: &mut World, from: Vec3, to: Vec3) -> bool {
    let time = now(world);
    let through: Vec<(Entity, f32, f32)> = grids(world)
        .into_iter()
        .filter_map(|(entity, low, high, _)| Some((entity, inside(from, to, low, high)?)))
        .map(|(e, (a, b))| (e, a, b))
        .collect();
    for &(entity, enter, leave) in &through {
        let (a, b) = (from.lerp(to, enter), from.lerp(to, leave));
        let mut holes = world.get::<SmokeHoles>(entity).cloned().unwrap_or_default();
        holes.shoot(a, b, time);
        world.insert(entity, holes);
    }
    !through.is_empty()
}

/// A blast at `centre`, as a grenade's: clearing every smoke within `radius`
/// metres of it, which fills back in over a few seconds.
pub fn blast(world: &mut World, centre: Vec3, radius: f32) {
    let time = now(world);
    let near: Vec<Entity> = grids(world)
        .into_iter()
        .filter(|(_, low, high, _)| centre.clamp(*low, *high).distance(centre) <= radius)
        .map(|(entity, ..)| entity)
        .collect();
    for entity in near {
        let mut holes = world.get::<SmokeHoles>(entity).cloned().unwrap_or_default();
        holes.blast(centre, radius, time);
        world.insert(entity, holes);
    }
}

/// How much of what is at `to` shows from `from` through the smoke between:
/// 1 for none in the way, near 0 hidden. As thick as the smoke is drawn,
/// though without its swirls: as far as it has spread, as it thins, with
/// its holes.
pub fn see_through(world: &World, from: Vec3, to: Vec3) -> f32 {
    let time = now(world);
    let mut depth = 0.0;
    for (entity, low, high, cell) in grids(world) {
        let Some((enter, leave)) = inside(from, to, low, high) else { continue };
        let (Some(smoke), Some(fill)) = (world.get::<Smoke>(entity), world.get::<SmokeFill>(entity)) else { continue };
        let holes = world.get::<SmokeHoles>(entity);
        let length = from.distance(to) * (leave - enter);
        let steps = (length / (cell * 0.5)).ceil().max(1.0);
        let step = length / steps;
        let age = time - fill.started;
        let grown = smoke.grown(age);
        for i in 0..steps as usize {
            let at = from.lerp(to, enter + (leave - enter) * (i as f32 + 0.5) / steps);
            let c = ((at - low) / cell).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(SMOKE_GRID as i32 - 1));
            let n = SMOKE_GRID as i32;
            let which = ((c.z * n + c.y) * n + c.x) as usize;
            let filled = smoke.filled(grown, fill.steps, fill.cells[which], fill.inside[which]);
            if filled <= 0.0 {
                continue;
            }
            let left = holes.map_or(1.0, |holes| holes.left(at, time));
            depth += filled * left * smoke.density * smoke.thickness(age) * step;
        }
    }
    (-(depth + crate::mist::depth_through(world, from, to))).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxear_physics::scene::{Collider, Rigidbody};

    fn spread(world: &mut World) -> SmokeFill {
        fill_smokes(world, 1.0);
        world.query_ref::<&SmokeFill>().into_iter().next().cloned().expect("filled")
    }

    #[test]
    fn smoke_fills_its_budget_round_a_wall_but_not_through_it() {
        let mut world = World::new();
        let smoke = Smoke { size: 6.0, cell: 0.5, ..Smoke::default() };
        world.spawn((smoke, Transform::from_position(Vec3::new(0.0, 1.0, 0.0))));
        // A wall a metre and a half along +X, four metres wide and high, thinner than a cell.
        let wall = Collider { size: [0.1, 4.0, 4.0], ..Collider::default() };
        world.spawn((wall, Transform::from_position(Vec3::new(1.5, 1.0, 0.0))));
        let fill = spread(&mut world);
        let count = fill.cells.iter().filter(|&&c| c != 0).count();
        // As much as its budget, but thin fingers, and the few cells laid down onto the wall's top under it.
        let budget = smoke.budget();
        assert!((budget * 9 / 10..budget + 32).contains(&count), "as much as its budget: {count} of {budget}");
        let cell_at = |at: Vec3| {
            let c = ((at - fill.origin) / 0.5).floor().as_ivec3();
            fill.cells[((c.z * 32 + c.y) * 32 + c.x) as usize]
        };
        assert!(cell_at(Vec3::new(1.0, 1.0, 0.0)) != 0, "up to the wall");
        let past = cell_at(Vec3::new(2.0, 1.0, 0.0));
        let round = cell_at(Vec3::new(1.0, 1.0, 0.0));
        assert!(past == 0 || past > round + 6, "behind it only the long way round: {past} against {round}");
        assert_eq!(fill.started, 1.0);
        // Moved, it fills again where it is now, keeping its start.
        let entity = world.query_ref::<(Entity, &Smoke)>().into_iter().next().unwrap().0;
        world.insert(entity, Transform::from_position(Vec3::new(-3.0, 1.0, 0.0)));
        fill_smokes(&mut world, 5.0);
        let moved = world.get::<SmokeFill>(entity).unwrap();
        assert_eq!((moved.filled_for.1.x, moved.started), (-3.0, 1.0));
    }

    #[test]
    fn in_the_open_smoke_lies_wider_than_tall_with_a_lumpy_edge() {
        let mut world = World::new();
        world.spawn((Smoke { size: 6.0, cell: 0.4, ..Smoke::default() }, Transform::from_position(Vec3::ZERO)));
        let fill = spread(&mut world);
        // How many cells out it reaches from the middle, each way.
        let reach = |way: IVec3| (1..16).take_while(|&k| fill.cells[index(IVec3::splat(16) + way * k)] != 0).count();
        let up = reach(IVec3::Y) as f32;
        let sideways: Vec<f32> =
            [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z].into_iter().map(|w| reach(w) as f32).collect();
        let wide = sideways.iter().sum::<f32>() / 4.0;
        assert!(wide > up * 1.2, "wider than tall: {wide} across, {up} up");
        // Lumpy: as far out round its edge, it is as many steps out here as more there.
        let out: Vec<u8> = (0..16)
            .map(|k| k as f32 / 16.0 * std::f32::consts::TAU)
            .map(|angle| IVec3::new((angle.cos() * 6.0).round() as i32, 0, (angle.sin() * 6.0).round() as i32))
            .map(|way| fill.cells[index(IVec3::splat(16) + way)])
            .collect();
        let (low, high) = out.iter().fold((u8::MAX, 0), |(l, h), &c| (l.min(c), h.max(c)));
        assert!(low > 0 && f32::from(high) > f32::from(low) * 1.2, "not a circle: {out:?}");
    }

    #[test]
    fn a_grenade_lying_against_a_wall_smokes_on_its_own_side() {
        let smoke = Smoke { size: 4.0, cell: 0.4, ..Smoke::default() };
        // A thin wall, too wide and high to go round, its face 0.05 to 0.3 metres from the grenade.
        for gap in [0.05, 0.1, 0.2, 0.3] {
            let mut world = World::new();
            world.spawn((smoke, Transform::from_position(Vec3::new(0.0, 0.1, -gap))));
            let wall = Collider { size: [40.0, 20.0, 0.3], ..Collider::default() };
            world.spawn((wall, Transform::from_position(Vec3::new(0.0, 0.0, 0.15))));
            let fill = spread(&mut world);
            let past = (0..fill.cells.len()).filter(|&at| fill.cells[at] != 0).any(|at| {
                let z = at / (32 * 32);
                fill.origin.z + (z as f32 + 0.5) * 0.4 > 0.3
            });
            assert!(!past, "none past the wall, {gap} m from it");
            assert!(fill.steps > 0, "but smoking on its own side, {gap} m from it");
        }
    }

    #[test]
    fn a_shot_through_smoke_lets_the_eye_through_for_a_second_and_a_blast_for_longer() {
        let mut world = World::new();
        world.spawn((
            Smoke { size: 6.0, cell: 0.5, spread: 0.1, ..Smoke::default() },
            Transform::from_position(Vec3::ZERO),
        ));
        fill_smokes(&mut world, 0.0);
        fill_smokes(&mut world, 2.0);
        let (eye, target) = (Vec3::new(-10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0));
        assert!(see_through(&world, eye, target) < 0.01, "hidden by the cloud");
        assert!(see_through(&world, Vec3::new(-10.0, 9.0, 0.0), Vec3::new(10.0, 9.0, 0.0)) == 1.0, "clear above it");
        assert!(shoot(&mut world, eye, target), "through the smoke");
        fill_smokes(&mut world, 2.2);
        assert!(see_through(&world, eye, target) > 0.9, "seen along the shot's tunnel");
        assert!(see_through(&world, eye + Vec3::Y, target + Vec3::Y) < 0.01, "but not a metre above it");
        fill_smokes(&mut world, 3.9);
        assert!(see_through(&world, eye, target) > 0.9, "still open two seconds on");
        fill_smokes(&mut world, 7.5);
        assert!(see_through(&world, eye, target) < 0.01, "filled back in");
        blast(&mut world, Vec3::ZERO, 2.5);
        fill_smokes(&mut world, 8.0);
        assert!(
            see_through(&world, Vec3::new(-2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)) > 0.7,
            "mostly cleared by the blast"
        );
        fill_smokes(&mut world, 18.0);
        assert!(see_through(&world, eye, target) < 0.01, "filled back in, slowly");
    }

    #[test]
    fn a_crate_stops_smoke_but_not_its_own_grenade_and_none_fills_inside_a_wall() {
        let mut world = World::new();
        let smoke = Smoke { size: 2.0, cell: 0.5, ..Smoke::default() };
        // The grenade's own collider, and a crate lying beside it.
        world.spawn((smoke, Collider::default(), Rigidbody::default(), Transform::from_position(Vec3::ZERO)));
        let crate_ = Collider { size: [1.5; 3], ..Collider::default() };
        world.spawn((crate_, Rigidbody::default(), Transform::from_position(Vec3::new(1.5, 0.0, 0.0))));
        let fill = spread(&mut world);
        assert!(fill.steps > 0, "its own grenade is no wall");
        let c = ((Vec3::new(1.5, 0.0, 0.0) - fill.origin) / 0.5).floor().as_ivec3();
        assert_eq!(fill.cells[index(c)], 0, "none inside the crate");
        let mut buried = World::new();
        buried.spawn((smoke, Transform::from_position(Vec3::ZERO)));
        buried.spawn((Collider { size: [4.0; 3], ..Collider::default() }, Transform::from_position(Vec3::ZERO)));
        assert!(spread(&mut buried).cells.iter().all(|&c| c == 0), "none inside a wall");
    }

    #[test]
    fn smoke_lies_on_the_floor_it_fills_over() {
        let mut world = World::new();
        world.spawn((
            Smoke { size: 3.0, cell: 0.4, ..Smoke::default() },
            Transform::from_position(Vec3::new(0.0, 0.3, 0.0)),
        ));
        // The floor's top at 0, through the cell under the middle's.
        let floor = Collider { size: [20.0, 1.0, 20.0], ..Collider::default() };
        world.spawn((floor, Transform::from_position(Vec3::new(0.0, -0.5, 0.0))));
        let fill = spread(&mut world);
        let at = |p: Vec3| {
            let c = ((p - fill.origin) / 0.4).floor().as_ivec3();
            fill.cells[((c.z * 32 + c.y) * 32 + c.x) as usize]
        };
        assert!(at(Vec3::new(0.0, -0.05, 0.0)) != 0, "reaching down into the floor's top");
        assert_eq!(at(Vec3::new(0.0, -0.9, 0.0)), 0, "but no deeper");
    }

    #[test]
    fn smoke_thins_towards_open_air_but_stays_thick_against_a_wall_and_the_floor() {
        let mut world = World::new();
        world.spawn((
            Smoke { size: 5.0, cell: 0.4, ..Smoke::default() },
            Transform::from_position(Vec3::new(0.0, 0.3, 0.0)),
        ));
        // The floor's top at 0, and a wall too high and wide to go round, its face 1.2 metres along +X.
        let floor = Collider { size: [20.0, 1.0, 20.0], ..Collider::default() };
        world.spawn((floor, Transform::from_position(Vec3::new(0.0, -0.5, 0.0))));
        let wall = Collider { size: [0.4, 6.0, 20.0], ..Collider::default() };
        world.spawn((wall, Transform::from_position(Vec3::new(1.4, 3.0, 0.0))));
        let fill = spread(&mut world);
        let at = |p: Vec3| {
            let c = ((p - fill.origin) / 0.4).floor().as_ivec3();
            (fill.cells[index(c)], fill.inside[index(c)])
        };
        // How deep the last filled cell is, going out from just over the middle of the floor along `way`.
        let rim = |way: Vec3| {
            let along = (0..40).map(|k| at(Vec3::new(0.0, 0.2, 0.0) + way * (k as f32 * 0.4)));
            along.take_while(|&(c, _)| c != 0).last().expect("filled").1
        };
        let (open, top) = (rim(-Vec3::X), rim(Vec3::Y));
        let (low, by_wall) = (at(Vec3::new(0.0, 0.2, 0.0)).1, at(Vec3::new(0.8, 0.2, 0.0)).1);
        assert!(open < 70 && top < 70, "thin at its edge in the open: {open} out to the side, {top} on top");
        assert!(low > 120, "thick down on the floor in its middle: {low}");
        assert!(by_wall > open * 3, "thick against the wall: {by_wall}, against {open} in the open");
        let matched = fill.cells.iter().zip(fill.inside.iter()).all(|(&c, &d)| (c == 0) == (d == 0));
        assert!(matched, "a depth for every filled cell, and none for the rest");
    }

    #[test]
    fn a_grenade_smokes_only_when_played_and_stays_where_it_started() {
        let mut world = World::new();
        let smoke = Smoke { size: 3.0, cell: 0.5, play_on_start: false, ..Smoke::default() };
        let grenade = world.spawn((smoke, Transform::from_position(Vec3::new(0.0, 0.05, 0.0))));
        // The ground it lies on, its middle in the ground's top.
        world.spawn((
            Collider { size: [20.0, 1.0, 20.0], ..Collider::default() },
            Transform::from_position(Vec3::new(0.0, -0.45, 0.0)),
        ));
        let mut physics = PhysicsScene::new();
        physics.ready(&world);
        world.insert_resource(physics);
        fill_smokes(&mut world, 1.0);
        assert!(world.get::<SmokeFill>(grenade).is_none(), "nothing until played");
        assert_eq!(values(&mut world, grenade, PLAYING, None), Some([0.0; 4]));
        values(&mut world, grenade, PLAY, Some([0.0; 4]));
        fill_smokes(&mut world, 2.0);
        let fill = world.get::<SmokeFill>(grenade).cloned().expect("played");
        assert!(fill.steps > 0, "from the free cell above the ground it lies in");
        assert_eq!(fill.started, 1.0, "from when it was played");
        // Rolled on, the cloud stays where it started.
        world.insert(grenade, Transform::from_position(Vec3::new(4.0, 0.05, 0.0)));
        fill_smokes(&mut world, 3.0);
        assert_eq!(world.get::<SmokeFill>(grenade).unwrap().origin, fill.origin);
        // Told to disperse, it is gone a disperse time later.
        values(&mut world, grenade, DISPERSE, Some([0.0; 4]));
        let fill = world.get::<SmokeFill>(grenade).unwrap().clone();
        assert_eq!(fill.ends, Some(3.0));
        assert!(fill.dispersed(&smoke, 4.5) > 0.4 && fill.dispersed(&smoke, 6.1) == 1.0);
        fill_smokes(&mut world, 6.5);
        assert_eq!(values(&mut world, grenade, PLAYING, None), Some([0.0; 4]), "dispersed");
        // Played again, it starts over where it is now.
        values(&mut world, grenade, PLAY, Some([0.0; 4]));
        fill_smokes(&mut world, 7.0);
        let again = world.get::<SmokeFill>(grenade).unwrap();
        assert_eq!((again.filled_for.1.x, again.started, again.ends), (4.0, 6.5, None));
    }

    #[test]
    fn turning_play_on_start_off_takes_the_cloud_away_until_played() {
        let mut world = World::new();
        let entity = world.spawn((Smoke { size: 2.0, cell: 0.5, ..Smoke::default() }, Transform::default()));
        fill_smokes(&mut world, 1.0);
        assert!(world.get::<SmokeFill>(entity).is_some());
        values(&mut world, entity, PLAY_ON_START, Some([0.0; 4]));
        fill_smokes(&mut world, 2.0);
        assert!(world.get::<SmokeFill>(entity).is_none());
    }

    #[test]
    fn a_full_smoke_fills_in_a_few_ticks_in_play() {
        let mut world = World::new();
        let smoke = Smoke::default();
        world.spawn((smoke, Transform::from_position(Vec3::new(0.0, 1.0, 0.0))));
        // A room six metres across with a door, round it.
        for (at, size) in [
            (Vec3::new(0.0, -0.1, 0.0), [6.0, 0.2, 6.0]),
            (Vec3::new(0.0, 3.1, 0.0), [6.0, 0.2, 6.0]),
            (Vec3::new(-3.0, 1.5, 0.0), [0.2, 3.0, 6.0]),
            (Vec3::new(0.0, 1.5, 3.0), [6.0, 3.0, 0.2]),
            (Vec3::new(0.0, 1.5, -3.0), [6.0, 3.0, 0.2]),
            (Vec3::new(3.0, 1.5, 1.8), [0.2, 3.0, 2.4]),
            (Vec3::new(3.0, 1.5, -1.8), [0.2, 3.0, 2.4]),
        ] {
            world.spawn((Collider { size, ..Collider::default() }, Transform::from_position(at)));
        }
        let mut physics = PhysicsScene::new();
        physics.ready(&world);
        let started = std::time::Instant::now();
        let (cells, ..) = fill(&world, &physics, &smoke, Vec3::new(0.0, 1.0, 0.0), None);
        let took = started.elapsed();
        assert!(cells.iter().any(|&c| c != 0));
        eprintln!("filled {} cells in {took:?}", cells.iter().filter(|&&c| c != 0).count());
        // In play it is filled over a few ticks, the same in the end.
        world.insert_resource(physics);
        let mut ticks = 0;
        while world.query_ref::<&SmokeFill>().into_iter().next().is_none() {
            fill_smokes(&mut world, 1.0 + ticks as f64 / 60.0);
            ticks += 1;
            assert!(ticks < 10, "filled within a few ticks");
        }
        assert!(ticks >= 2, "over more than one tick: {ticks}");
        let sliced = world.query_ref::<&SmokeFill>().into_iter().next().unwrap().clone();
        assert_eq!(&sliced.cells[..], &cells[..]);
        assert_eq!(sliced.started, 1.0, "from when it began");
    }

    /// Ticks `world` in play at 60 a second from `from` for `seconds`: the time it has got to.
    fn play(world: &mut World, from: f64, seconds: f64) -> f64 {
        let ticks = (seconds * 60.0) as u32;
        for tick in 1..=ticks {
            fill_smokes(world, from + f64::from(tick) / 60.0);
        }
        from + f64::from(ticks) / 60.0
    }

    /// Where each filled cell of `world`'s smoke is drawn, carried on by the wind as it is.
    fn drawn(world: &World) -> Vec<Vec3> {
        let fill = world.query_ref::<&SmokeFill>().into_iter().next().cloned().expect("filled");
        let cell = fill.filled_for.0.cell;
        let n = SMOKE_GRID as i32;
        (0..fill.cells.len())
            .filter(|&at| fill.cells[at] != 0)
            .map(|at| IVec3::new(at as i32 % n, (at as i32 / n) % n, at as i32 / (n * n)))
            .map(|c| fill.origin + fill.drift + (c.as_vec3() + 0.5) * cell)
            .collect()
    }

    #[test]
    fn smoke_leans_downwind_as_far_as_its_wind_says() {
        let reach = |wind: f32| {
            let mut world = World::new();
            // A breeze along +Z.
            world.spawn((voxear_render::WindZone::default(), Transform::default()));
            world.spawn((
                Smoke { size: 6.0, cell: 0.4, wind, ..Smoke::default() },
                Transform::from_position(Vec3::ZERO),
            ));
            let fill = spread(&mut world);
            let out = |way: IVec3| (1..16).take_while(|&k| fill.cells[index(IVec3::splat(16) + way * k)] != 0).count();
            (out(IVec3::Z), out(-IVec3::Z))
        };
        let (down, up) = reach(1.0);
        assert!(down > up + 2, "downwind {down} cells, upwind {up}");
        let (down, up) = reach(0.0);
        assert!(down.abs_diff(up) <= 2, "with Wind 0 it stays round: {down} and {up}");
    }

    #[test]
    fn in_play_the_wind_carries_smoke_on_but_not_through_a_wall() {
        let mut world = World::new();
        // A light air along +Z, a metre and a half a second.
        let air = voxear_render::WindZone { strength: 0.3, ..voxear_render::WindZone::default() };
        world.spawn((air, Transform::default()));
        let smoke = Smoke { size: 6.0, cell: 0.4, wind: 1.0, ..Smoke::default() };
        world.spawn((smoke, Transform::from_position(Vec3::Y)));
        // A floor, and a wall across the wind ten metres downwind.
        let floor = Collider { size: [60.0, 0.2, 60.0], ..Collider::default() };
        world.spawn((floor, Transform::from_position(-0.1 * Vec3::Y)));
        let wall = Collider { size: [60.0, 20.0, 0.3], ..Collider::default() };
        world.spawn((wall, Transform::from_position(Vec3::new(0.0, 10.0, 10.0))));
        let mut physics = PhysicsScene::new();
        physics.ready(&world);
        world.insert_resource(physics);
        let now = play(&mut world, 1.0, 0.5);
        let middle = |cells: &[Vec3]| cells.iter().copied().sum::<Vec3>() / cells.len().max(1) as f32;
        let first = middle(&drawn(&world));
        let now = play(&mut world, now, 2.0);
        let moved = middle(&drawn(&world)) - first;
        assert!(moved.z > 2.0 && moved.z < 4.0 && moved.x.abs() < 0.6, "carried downwind at the air's speed: {moved}");
        // On to the wall, and pressed against it.
        play(&mut world, now, 6.0);
        let carried = drawn(&world);
        let through = carried.iter().filter(|at| at.z > 10.3).count();
        assert_eq!(through, 0, "{through} cells past the wall");
        let against = carried.iter().filter(|at| at.z > 9.0).count();
        assert!(against > 100, "lying against the wall: {against} cells within a metre of it");
    }

    #[test]
    fn in_play_a_door_opening_lets_the_smoke_out() {
        let mut world = World::new();
        world.spawn((Smoke::default(), Transform::from_position(Vec3::new(0.0, 1.0, 0.0))));
        // A shut room six metres across: its door, along +X, is a collider of its own.
        for (at, size) in [
            (Vec3::new(0.0, -0.1, 0.0), [6.0, 0.2, 6.0]),
            (Vec3::new(0.0, 3.1, 0.0), [6.0, 0.2, 6.0]),
            (Vec3::new(-3.0, 1.5, 0.0), [0.2, 3.0, 6.0]),
            (Vec3::new(0.0, 1.5, 3.0), [6.0, 3.0, 0.2]),
            (Vec3::new(0.0, 1.5, -3.0), [6.0, 3.0, 0.2]),
            (Vec3::new(3.0, 1.5, 1.8), [0.2, 3.0, 2.4]),
            (Vec3::new(3.0, 1.5, -1.8), [0.2, 3.0, 2.4]),
        ] {
            world.spawn((Collider { size, ..Collider::default() }, Transform::from_position(at)));
        }
        let door = world.spawn((
            Collider { size: [0.2, 3.0, 1.2], ..Collider::default() },
            Transform::from_position(Vec3::new(3.0, 1.5, 0.0)),
        ));
        let mut physics = PhysicsScene::new();
        physics.ready(&world);
        world.insert_resource(physics);
        let now = play(&mut world, 1.0, 1.0);
        let outside = |world: &World| drawn(world).iter().filter(|at| at.x > 3.3).count();
        assert_eq!(outside(&world), 0, "shut in");
        // The door opens: taken away, as physics sees it.
        world.despawn(door);
        let mut physics = world.remove_resource::<PhysicsScene>().unwrap();
        physics.ready(&world);
        world.insert_resource(physics);
        play(&mut world, now, 2.5);
        assert!(outside(&world) > 20, "out through the door: {} cells", outside(&world));
    }
}
