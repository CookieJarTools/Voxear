//! Decals' rows: a Decal component's picture, colour, opacity, glow and how
//! it fades on surfaces turned away; and the mark a Particle System leaves
//! where its particles strike, among the system's own rows.

use voxear_assets::AssetKind;
use voxear_ecs::{Entity, World};
use voxear_engine::Game;
use voxear_render::{BuiltinDecal, Decal, DecalPicture, HitDecal, ParticleCollision, ParticleSystem};

use crate::fields::Pick;
use crate::props::{Part, Prop, Value};

/// A value of a Decal, or of the mark a Particle System leaves on a strike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecalField {
    Picture,
    Color,
    Opacity,
    Glow,
    GlowColor,
    AngleFade,
    Pixels,
    /// The Particle System's: whether it leaves marks, then theirs.
    Leaves,
    HitPicture,
    HitColor,
    HitOpacity,
    HitGlow,
    HitGlowColor,
    HitSize,
    HitLife,
    HitChance,
    HitLeastSpeed,
    HitPixels,
}

use DecalField as F;

const FIELDS: [DecalField; 7] = [F::Picture, F::Color, F::Opacity, F::Glow, F::GlowColor, F::AngleFade, F::Pixels];
const HIT_FIELDS: [DecalField; 10] = [
    F::HitPicture,
    F::HitColor,
    F::HitOpacity,
    F::HitGlow,
    F::HitGlowColor,
    F::HitSize,
    F::HitLife,
    F::HitChance,
    F::HitLeastSpeed,
    F::HitPixels,
];

/// Its rows, the glow's colour only with a glow.
pub fn props(world: &World, entity: Entity) -> Vec<Prop> {
    let Some(decal) = world.get::<Decal>(entity) else { return Vec::new() };
    let rows = FIELDS.into_iter().filter(|field| *field != F::GlowColor || decal.glow > 0.0);
    rows.map(Prop::Decal).collect()
}

/// A Particle System's rows for the marks it leaves: whether it does, once
/// its particles strike things, and theirs when it does.
pub fn particle_props(system: &ParticleSystem) -> Vec<Prop> {
    if system.collision == ParticleCollision::Off {
        return Vec::new();
    }
    let Some(hit) = system.hit_decal else { return vec![Prop::Decal(F::Leaves)] };
    let rows = HIT_FIELDS.into_iter().filter(|field| *field != F::HitGlowColor || hit.glow > 0.0);
    std::iter::once(F::Leaves).chain(rows).map(Prop::Decal).collect()
}

/// The part a field is shown in.
pub fn part(field: DecalField) -> Part {
    match field {
        F::Picture | F::Color | F::Opacity | F::Glow | F::GlowColor | F::AngleFade | F::Pixels => Part::Decal,
        _ => Part::ParticleSystem,
    }
}

pub fn label(field: DecalField) -> String {
    match field {
        F::Picture | F::HitPicture => "Picture",
        F::Color | F::HitColor => "Color",
        F::Opacity | F::HitOpacity => "Opacity",
        F::Glow | F::HitGlow => "Glow",
        F::GlowColor | F::HitGlowColor => "Glow Color",
        F::AngleFade => "Angle Fade",
        F::Leaves => "Hit Decals",
        F::HitSize => "Decal Size",
        F::HitLife => "Decal Life",
        F::HitChance => "Decal Chance",
        F::HitLeastSpeed => "Least Speed",
        F::Pixels | F::HitPixels => "Pixels",
    }
    .to_string()
}

pub fn tooltip(field: DecalField) -> &'static str {
    match field {
        F::Picture | F::HitPicture => {
            "A built-in mark, or one of the project's pictures: its colour tints, its alpha says where."
        }
        F::Color | F::HitColor => "What it tints the surface: black darkens it, white leaves it be.",
        F::Opacity | F::HitOpacity => "How much it shows.",
        F::Glow => "How brightly it glows over the surface, as a hot scorch does. 0 for none.",
        F::HitGlow => "How brightly each glows as it is left, cooling over the first fifth of its life.",
        F::GlowColor | F::HitGlowColor => "The colour it glows.",
        F::AngleFade => "How much it fades on surfaces turned away from its Z. 0 lays it on all alike.",
        F::Leaves => "Leaves a decal where each particle strikes something.",
        F::HitSize => "How wide each decal is, between the two.",
        F::HitLife => "How long each lasts, the last fifth of it fading.",
        F::HitChance => "The share of strikes that leave one.",
        F::HitLeastSpeed => "The least speed a strike leaves one at, so a particle rolling to rest leaves no trail.",
        F::Pixels | F::HitPixels => "Drawn in this many square pixels across, as block textures are. 0 is smooth.",
    }
}

pub fn key(field: DecalField) -> &'static str {
    match field {
        F::Picture => "picture",
        F::Color => "color",
        F::Opacity => "opacity",
        F::Glow => "glow",
        F::GlowColor => "glow_color",
        F::AngleFade => "angle_fade",
        F::Leaves => "hit_decal",
        F::HitPicture => "hit_decal.picture",
        F::HitColor => "hit_decal.color",
        F::HitOpacity => "hit_decal.opacity",
        F::HitGlow => "hit_decal.glow",
        F::HitGlowColor => "hit_decal.glow_color",
        F::HitSize => "hit_decal.size",
        F::HitLife => "hit_decal.life",
        F::HitChance => "hit_decal.chance",
        F::HitLeastSpeed => "hit_decal.least_speed",
        F::Pixels => "pixels",
        F::HitPixels => "hit_decal.pixels",
    }
}

pub fn unit(field: DecalField) -> Option<&'static str> {
    match field {
        F::HitSize => Some("m"),
        F::HitLife => Some("s"),
        F::HitLeastSpeed => Some("m/s"),
        _ => None,
    }
}

fn picture_value(game: &Game, picture: DecalPicture) -> Value {
    Value::Asset(match picture {
        DecalPicture::Builtin(decal) => decal.name().into(),
        DecalPicture::Asset(guid) => crate::props::guid_label(game, Some(guid)),
    })
}

pub fn get(game: &Game, entity: Entity, field: DecalField) -> Option<Value> {
    let world = &game.engine.world;
    if part(field) == Part::Decal {
        let d = world.get::<Decal>(entity)?;
        return Some(match field {
            F::Picture => picture_value(game, d.picture),
            F::Color => Value::Color(d.color),
            F::Opacity => Value::Number(d.opacity),
            F::Glow => Value::Number(d.glow),
            F::GlowColor => Value::Color(d.glow_color),
            F::Pixels => Value::Whole(i64::from(d.pixels)),
            _ => Value::Number(d.angle_fade),
        });
    }
    let system = world.get::<ParticleSystem>(entity)?;
    if field == F::Leaves {
        return Some(Value::Toggle(system.hit_decal.is_some()));
    }
    let h = system.hit_decal?;
    Some(match field {
        F::HitPicture => picture_value(game, h.picture),
        F::HitColor => Value::Color(h.color),
        F::HitOpacity => Value::Number(h.opacity),
        F::HitGlow => Value::Number(h.glow),
        F::HitGlowColor => Value::Color(h.glow_color),
        F::HitSize => Value::Vector(h.size.to_vec()),
        F::HitLife => Value::Number(h.life),
        F::HitChance => Value::Number(h.chance),
        F::HitPixels => Value::Whole(i64::from(h.pixels)),
        _ => Value::Number(h.least_speed),
    })
}

/// How many square pixels across, from a whole number or a number.
fn pixels(value: Value) -> Option<u32> {
    match value {
        Value::Whole(n) => Some(n.clamp(0, 256) as u32),
        Value::Number(n) => Some(n.round().clamp(0.0, 256.0) as u32),
        _ => None,
    }
}

fn colour(c: [f32; 3]) -> [f32; 3] {
    c.map(|channel| channel.clamp(0.0, 16.0))
}

pub fn set(game: &mut Game, entity: Entity, field: DecalField, value: Value) -> bool {
    let world = &mut game.engine.world;
    if part(field) == Part::Decal {
        let Some(d) = world.get_mut::<Decal>(entity) else { return false };
        match (field, value) {
            (F::Color, Value::Color(c)) => d.color = colour(c),
            (F::Opacity, Value::Number(n)) => d.opacity = n.clamp(0.0, 1.0),
            (F::Glow, Value::Number(n)) => d.glow = n.clamp(0.0, 100.0),
            (F::GlowColor, Value::Color(c)) => d.glow_color = colour(c),
            (F::AngleFade, Value::Number(n)) => d.angle_fade = n.clamp(0.0, 1.0),
            (F::Pixels, value) => {
                let Some(count) = pixels(value) else { return false };
                d.pixels = count;
            }
            _ => return false,
        }
        return true;
    }
    let Some(system) = world.get_mut::<ParticleSystem>(entity) else { return false };
    if let (F::Leaves, Value::Toggle(on)) = (field, &value) {
        system.hit_decal = on.then(|| system.hit_decal.unwrap_or_default());
        return true;
    }
    let Some(h) = system.hit_decal.as_mut() else { return false };
    match (field, value) {
        (F::HitColor, Value::Color(c)) => h.color = colour(c),
        (F::HitOpacity, Value::Number(n)) => h.opacity = n.clamp(0.0, 1.0),
        (F::HitGlow, Value::Number(n)) => h.glow = n.clamp(0.0, 100.0),
        (F::HitGlowColor, Value::Color(c)) => h.glow_color = colour(c),
        (F::HitSize, Value::Vector(v)) if v.len() >= 2 => {
            let least = v[0].clamp(0.01, 50.0);
            h.size = [least, v[1].clamp(least, 50.0)];
        }
        (F::HitLife, Value::Number(n)) => h.life = n.clamp(0.1, 3600.0),
        (F::HitChance, Value::Number(n)) => h.chance = n.clamp(0.0, 1.0),
        (F::HitLeastSpeed, Value::Number(n)) => h.least_speed = n.clamp(0.0, 1000.0),
        (F::HitPixels, value) => {
            let Some(count) = pixels(value) else { return false };
            h.pixels = count;
        }
        _ => return false,
    }
    true
}

/// The pictures a decal may take: the built-in ones, then the project's.
pub fn picks(game: &Game) -> Vec<(String, Pick)> {
    let mut found: Vec<(String, Pick)> = BuiltinDecal::ALL
        .iter()
        .map(|decal| (decal.name().to_string(), Pick::Asset(Some(decal.reference()))))
        .collect();
    found.extend(crate::fields::assets_of(game, Some(AssetKind::Texture)).into_iter().skip(1));
    found
}

/// Sets a decal's picture from what was picked: a built-in one by its
/// reference, or one of the project's pictures by its path.
pub fn pick(game: &mut Game, entity: Entity, field: DecalField, choice: Option<&String>) -> bool {
    let picture = match choice {
        None => DecalPicture::default(),
        Some(path) => {
            match path.parse::<DecalPicture>().ok().filter(|picture| matches!(picture, DecalPicture::Builtin(_))) {
                Some(builtin) => builtin,
                None => match game.content.parse(path).ok().and_then(|reference| reference.guid()) {
                    Some(guid) => DecalPicture::Asset(guid),
                    None => return false,
                },
            }
        }
    };
    let world = &mut game.engine.world;
    match field {
        F::Picture => world.get_mut::<Decal>(entity).map(|d| d.picture = picture).is_some(),
        F::HitPicture => {
            let hit = world.get_mut::<ParticleSystem>(entity).and_then(|system| system.hit_decal.as_mut());
            hit.map(|h: &mut HitDecal| h.picture = picture).is_some()
        }
        _ => false,
    }
}

pub fn add(world: &mut World, entity: Entity) {
    world.insert(entity, Decal::default());
}

pub fn remove(world: &mut World, entity: Entity) {
    world.remove::<Decal>(entity);
}

/// Adds the Decal part where `entity` has the component.
pub fn parts(world: &World, entity: Entity, parts: &mut Vec<Part>) {
    if world.has::<Decal>(entity) {
        parts.push(Part::Decal);
    }
}

#[cfg(test)]
mod tests {
    use voxear_scene::Transform;

    use super::*;

    #[test]
    fn a_decal_shows_its_glow_colour_only_when_it_glows() {
        let mut world = World::new();
        let obj = world.spawn((Transform::default(), Decal::default()));
        assert!(!props(&world, obj).contains(&Prop::Decal(F::GlowColor)));
        world.get_mut::<Decal>(obj).unwrap().glow = 2.0;
        assert!(props(&world, obj).contains(&Prop::Decal(F::GlowColor)));
        // Square pixels for a block world, as a number or a whole one.
        assert_eq!(pixels(Value::Number(15.6)), Some(16));
        assert_eq!(pixels(Value::Whole(-3)), Some(0));
    }

    #[test]
    fn a_particle_system_offers_marks_only_once_its_particles_strike_things() {
        let mut system = ParticleSystem::default();
        assert!(particle_props(&system).is_empty());
        system.collision = ParticleCollision::Depth;
        assert_eq!(particle_props(&system), [Prop::Decal(F::Leaves)]);
        system.hit_decal = Some(HitDecal::default());
        let rows = particle_props(&system);
        assert!(rows.contains(&Prop::Decal(F::HitSize)) && !rows.contains(&Prop::Decal(F::HitGlowColor)));
    }
}
