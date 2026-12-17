//! Chromatic distortion in the world: a shockwave's ring, a blast's bulge,
//! ripples, a portal's twist, a lens's pull and heat haze, each bending the
//! picture behind it and splitting its colours as it bends.
//!
//! A **Distortion** on an Obj is a shape drawn without a picture, facing the
//! camera or lying flat on its Obj, into the frame's distortion image: how
//! far each pixel's picture is moved, and how far its colours are split
//! apart (`shaders/post.slang`'s `distortionFragment`). Particle Systems
//! drawn as Distortion add to the same image, and the Composite reads it,
//! with the screen-wide distortion of `[post.distortion]`, to move and split
//! the finished picture.
//!
//! A Distortion with a duration plays once, or again and again: it grows
//! from its middle and fades, or fades in and out where it does not grow.
//! [`DistortionPreset`] makes the common ones, and [`ScreenPulse`] the
//! quick screen-wide ones a hit or a blast gives (`ScreenPulses`).

use serde::{Deserialize, Serialize};
use voxear_core::math::{Mat4, Vec3};
use voxear_ecs::{Component, Entity, World};
use voxear_scene::{Destroying, Transform, WorldTransform};

use crate::{gpu::GpuDistortion, post::ScreenDistortion};

/// The most Distortions a frame draws, the nearest the camera.
pub const MAX_DISTORTIONS: usize = 64;

/// The shape a Distortion bends the picture in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistortionShape {
    /// A ring that bends what is under it: a shockwave.
    #[default]
    Ring,
    /// A disc that swells what is behind it out from its middle: a blast.
    Disk,
    /// Rings within rings, moving out: a ripple.
    Ripple,
    /// What is behind it turned about its middle: a portal, a vortex.
    Twist,
    /// What is behind it drawn in and enlarged, as through a lens.
    Zoom,
    /// A shimmer rising through it, as over a fire or hot ground.
    Haze,
}

impl DistortionShape {
    pub const ALL: [Self; 6] = [Self::Ring, Self::Disk, Self::Ripple, Self::Twist, Self::Zoom, Self::Haze];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ring => "Ring",
            Self::Disk => "Disk",
            Self::Ripple => "Ripple",
            Self::Twist => "Twist",
            Self::Zoom => "Zoom",
            Self::Haze => "Haze",
        }
    }

    /// As shaders number it (`DISTORT_RING` and on in `common.slang`).
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|shape| *shape == self).unwrap_or(0) as u32
    }
}

/// Which way a Distortion faces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistortionFacing {
    /// Always square to the camera, as most bursts are.
    #[default]
    Camera,
    /// Lying on its Obj's X–Z plane: a ring running out across the ground.
    Flat,
}

impl DistortionFacing {
    pub const ALL: [Self; 2] = [Self::Camera, Self::Flat];

    pub fn name(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::Flat => "Flat",
        }
    }
}

/// Bends the picture behind its Obj and splits its colours, in a shape.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Distortion {
    pub shape: DistortionShape,
    pub facing: DistortionFacing,
    /// How far out it reaches from its Obj, in metres.
    pub radius: f32,
    /// How far it moves the picture, as a share of its own size on screen:
    /// 0.05 is a faint bend, 0.3 a hard one. Below 0 bends the other way.
    pub strength: f32,
    /// How far colours split apart as it bends them: 0 bends them together,
    /// 1 splits red and blue each a whole bend apart.
    pub split: f32,
    /// How wide a Ring's band, or a Ripple's waves, are, as a share of its
    /// radius.
    pub width: f32,
    /// Advanced: turns what it moves about its middle as well, in degrees,
    /// most at its middle: a Twist's whole turn, or a twisted ring.
    pub twist: f32,
    /// Advanced: how fast a Ripple's waves and a Haze's shimmer move.
    pub speed: f32,
    /// Advanced: steps across its radius, for a blocky look, as of voxels:
    /// 0 for smooth.
    pub blocks: u32,
    /// Seconds it plays for, growing out from its middle and fading; 0 for
    /// always, as it is.
    pub duration: f32,
    /// Plays again each time it ends.
    pub looping: bool,
    /// While it plays, it grows from its middle and fades as it goes; off,
    /// it keeps its size and fades in and out.
    pub grow: bool,
    /// Its Obj is destroyed once it has played, as a burst's is.
    pub destroy_when_done: bool,
}

impl Component for Distortion {}

impl Default for Distortion {
    fn default() -> Self {
        Self {
            shape: DistortionShape::Ring,
            facing: DistortionFacing::Camera,
            radius: 3.0,
            strength: 0.12,
            split: 0.5,
            width: 0.3,
            twist: 0.0,
            speed: 1.0,
            blocks: 0,
            duration: 0.0,
            looping: false,
            grow: true,
            destroy_when_done: false,
        }
    }
}

/// When a Distortion started playing, in the renderer's time: set by the
/// engine. Without one, it started when time began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistortionPlayback {
    pub started: f32,
}

impl Component for DistortionPlayback {}

impl Distortion {
    /// How far it has played at `age` seconds, from 0 to 1, and whether it
    /// still shows: always for one with no duration or a looping one.
    pub fn played(&self, age: f32) -> (f32, bool) {
        if self.duration <= 0.0 {
            return (0.0, true);
        }
        let share = age.max(0.0) / self.duration;
        match self.looping {
            true => (share.fract(), true),
            false => (share.min(1.0), share < 1.0),
        }
    }

    /// Its radius and strength `age` seconds after it started: as they are
    /// without a duration; growing out and fading as it plays; or fading in
    /// and out where it does not grow. `None` once it has played.
    pub fn now(&self, age: f32) -> Option<(f32, f32)> {
        let (t, shows) = self.played(age);
        if !shows {
            return None;
        }
        if self.duration <= 0.0 {
            return Some((self.radius, self.strength));
        }
        Some(match self.grow {
            true => {
                let out = 1.0 - (1.0 - t).powi(3);
                (self.radius * (0.05 + 0.95 * out), self.strength * (1.0 - t).powf(1.5))
            }
            false => {
                let edge = |x: f32| (x / 0.2).clamp(0.0, 1.0);
                (self.radius, self.strength * edge(t) * edge(1.0 - t))
            }
        })
    }

    /// Whether it has played to its end and is not to play again.
    pub fn done(&self, age: f32) -> bool {
        self.duration > 0.0 && !self.looping && age >= self.duration
    }
}

/// The common kinds of Distortion, ready made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistortionPreset {
    /// A ring running out from a blast, splitting colours as it goes.
    Shockwave,
    /// A ring running out across the ground.
    GroundShockwave,
    /// A sudden swelling of the air, hard and short.
    Blast,
    /// Rings within rings, moving out and fading.
    Ripple,
    /// A shimmer rising, always: over a fire or a hot vent.
    HeatHaze,
    /// What is behind it turning about its middle, always.
    Portal,
    /// What is behind it drawn in and enlarged, always.
    Lens,
    /// A shockwave in hard steps, as of voxels.
    BlockShockwave,
}

impl DistortionPreset {
    pub const ALL: [Self; 8] = [
        Self::Shockwave,
        Self::GroundShockwave,
        Self::Blast,
        Self::Ripple,
        Self::HeatHaze,
        Self::Portal,
        Self::Lens,
        Self::BlockShockwave,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Shockwave => "Shockwave",
            Self::GroundShockwave => "Ground Shockwave",
            Self::Blast => "Blast",
            Self::Ripple => "Ripple",
            Self::HeatHaze => "Heat Haze",
            Self::Portal => "Portal",
            Self::Lens => "Lens",
            Self::BlockShockwave => "Block Shockwave",
        }
    }

    /// Its Distortion, `size` times as large as it is made: those that play
    /// once destroy their Obj when they are done.
    pub fn distortion(self, size: f32) -> Distortion {
        let base = Distortion { radius: 3.0 * size.max(0.01), ..Distortion::default() };
        let burst = |duration: f32| Distortion { duration, destroy_when_done: true, ..base };
        match self {
            Self::Shockwave => Distortion { strength: 0.18, split: 0.8, width: 0.25, ..burst(0.7) },
            Self::GroundShockwave => Distortion {
                facing: DistortionFacing::Flat,
                radius: 5.0 * size.max(0.01),
                strength: 0.15,
                split: 0.6,
                width: 0.2,
                ..burst(0.9)
            },
            Self::Blast => Distortion {
                shape: DistortionShape::Disk,
                radius: 2.0 * size.max(0.01),
                strength: 0.3,
                split: 1.0,
                ..burst(0.35)
            },
            Self::Ripple => {
                Distortion { shape: DistortionShape::Ripple, strength: 0.06, split: 0.6, width: 0.2, ..burst(1.4) }
            }
            Self::HeatHaze => Distortion {
                shape: DistortionShape::Haze,
                radius: 1.5 * size.max(0.01),
                strength: 0.05,
                split: 0.3,
                speed: 1.0,
                ..base
            },
            Self::Portal => Distortion {
                shape: DistortionShape::Twist,
                radius: 2.0 * size.max(0.01),
                strength: 0.1,
                split: 0.7,
                twist: 120.0,
                speed: 0.5,
                ..base
            },
            Self::Lens => Distortion { shape: DistortionShape::Zoom, strength: 0.25, split: 0.4, ..base },
            Self::BlockShockwave => Distortion { strength: 0.2, split: 0.8, width: 0.3, blocks: 8, ..burst(0.8) },
        }
    }
}

/// Quick screen-wide distortions, laid over `[post.distortion]` for a
/// moment and gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenPulse {
    /// The picture jolts in from its edges, colours split: being hit.
    Hit,
    /// The edges split red and bend, slower: being badly hurt.
    Damage,
    /// A ring runs out from the middle of the screen.
    Shockwave,
    /// The picture tears into shifted bands for a moment.
    Glitch,
}

impl ScreenPulse {
    pub const ALL: [Self; 4] = [Self::Hit, Self::Damage, Self::Shockwave, Self::Glitch];

    pub fn name(self) -> &'static str {
        match self {
            Self::Hit => "Hit",
            Self::Damage => "Damage",
            Self::Shockwave => "Shockwave",
            Self::Glitch => "Glitch",
        }
    }

    /// How long it lasts, in seconds.
    pub fn duration(self) -> f32 {
        match self {
            Self::Hit => 0.25,
            Self::Damage => 0.6,
            Self::Shockwave => 0.7,
            Self::Glitch => 0.4,
        }
    }

    /// `under` with this pulse laid over it, `t` of the way through it from
    /// 0 to 1, `strength` times as strong as it is made.
    pub fn over(self, mut under: ScreenDistortion, t: f32, strength: f32) -> ScreenDistortion {
        let t = t.clamp(0.0, 1.0);
        let fade = (1.0 - t) * (1.0 - t) * strength;
        match self {
            Self::Hit => {
                under.lens += 0.35 * fade;
                under.fringe += 0.6 * fade;
            }
            Self::Damage => {
                // In quick, then out slowly.
                let swell = (t / 0.15).min(1.0) * (1.0 - t).powf(1.2) * strength;
                under.lens += 0.25 * swell;
                under.tint =
                    mix3(under.tint, [1.0, 0.12, 0.08], (swell / (under.tint_amount + swell).max(1e-4)).min(1.0));
                under.tint_amount += 0.5 * swell;
                under.fringe += 0.4 * swell;
            }
            Self::Shockwave => {
                let ring = 0.9 * strength * (1.0 - t).powf(1.5);
                if ring > under.pulse {
                    under.pulse = ring;
                    under.pulse_radius = 0.05 + 1.4 * (1.0 - (1.0 - t).powi(2));
                    under.pulse_width = 0.18;
                }
            }
            Self::Glitch => under.glitch = (under.glitch + fade).min(1.0),
        }
        under
    }
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The screen pulses playing now, as a world resource: each with when it
/// started, in the renderer's time, and how strong it is. Laid over the
/// view's `[post.distortion]` as it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenPulses {
    pub playing: Vec<(ScreenPulse, f32, f32)>,
}

impl ScreenPulses {
    /// `distortion` with every pulse still playing at `time` laid over it.
    pub fn over(&self, mut distortion: ScreenDistortion, time: f32) -> ScreenDistortion {
        for &(pulse, started, strength) in &self.playing {
            let t = (time - started) / pulse.duration();
            if (0.0..1.0).contains(&t) {
                distortion = pulse.over(distortion, t, strength);
            }
        }
        distortion
    }

    /// Lets go of the pulses that have ended by `time`.
    pub fn prune(&mut self, time: f32) {
        self.playing.retain(|(pulse, started, _)| time - started < pulse.duration());
    }
}

/// This frame's Distortions as the shaders read them, the nearest `camera`
/// first, at `time`.
pub(crate) fn gather(world: &World, (camera, sees): (Vec3, &dyn Fn(Entity) -> bool), time: f32) -> Vec<GpuDistortion> {
    let query =
        world.query_ref::<(Entity, &Distortion, &Transform, Option<&WorldTransform>, Option<&DistortionPlayback>)>();
    let mut found: Vec<(f32, GpuDistortion)> = query
        .without::<Destroying>()
        .into_iter()
        .filter(|(entity, ..)| sees(*entity))
        .filter_map(|(_, distortion, transform, at, playback)| {
            let model = at.map_or_else(|| transform.matrix(), |w| w.0);
            let age = time - playback.map_or(0.0, |p| p.started);
            let gpu = gpu(distortion, model, age, time)?;
            Some((Vec3::from(gpu.center).distance_squared(camera), gpu))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.truncate(MAX_DISTORTIONS);
    found.into_iter().map(|(_, gpu)| gpu).collect()
}

/// A Distortion on an Obj placed by `model`, `age` seconds after it
/// started, as the shaders read it: none once it has played, or where it
/// bends nothing.
pub(crate) fn gpu(distortion: &Distortion, model: Mat4, age: f32, time: f32) -> Option<GpuDistortion> {
    let (radius, strength) = distortion.now(age)?;
    if radius <= 0.0 || strength == 0.0 {
        return None;
    }
    let (across, up) = match distortion.facing {
        DistortionFacing::Camera => (Vec3::ZERO, Vec3::ZERO),
        DistortionFacing::Flat => {
            (model.x_axis.truncate().normalize_or(Vec3::X), model.z_axis.truncate().normalize_or(Vec3::Z))
        }
    };
    Some(GpuDistortion {
        center: model.w_axis.truncate().to_array(),
        radius,
        across: across.to_array(),
        strength: strength.clamp(-2.0, 2.0),
        up: up.to_array(),
        width: distortion.width.clamp(0.01, 1.0),
        shape: distortion.shape.index(),
        split: distortion.split.clamp(0.0, 4.0),
        twist: distortion.twist.clamp(-1080.0, 1080.0).to_radians(),
        blocks: distortion.blocks.min(64) as f32,
        phase: time * distortion.speed.clamp(0.0, 20.0),
        _pad: [0.0; 3],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_grows_out_fades_and_ends() {
        let burst = DistortionPreset::Shockwave.distortion(1.0);
        let (early, strong) = burst.now(0.05).unwrap();
        let (late, faint) = burst.now(0.6).unwrap();
        assert!(late > early && faint < strong, "grown and faded");
        assert!(burst.now(0.8).is_none() && burst.done(0.8) && burst.destroy_when_done);
    }

    #[test]
    fn a_steady_one_stays_and_a_looping_one_plays_again() {
        let haze = DistortionPreset::HeatHaze.distortion(1.0);
        assert_eq!(haze.now(100.0), Some((haze.radius, haze.strength)));
        assert!(!haze.done(100.0));
        let looping = Distortion { duration: 1.0, looping: true, ..Distortion::default() };
        assert_eq!(looping.now(0.25), looping.now(1.25));
        assert!(!looping.done(5.0));
    }

    #[test]
    fn the_nearest_are_drawn_and_played_ones_are_not() {
        let mut world = World::new();
        let near = Transform::from_position(Vec3::new(0.0, 0.0, 1.0));
        let far = Transform::from_position(Vec3::new(0.0, 0.0, 50.0));
        world.spawn((Distortion::default(), far));
        world.spawn((Distortion::default(), near));
        let burst = DistortionPreset::Blast.distortion(1.0);
        world.spawn((burst, near, DistortionPlayback { started: 0.0 }));
        let drawn = gather(&world, (Vec3::ZERO, &|_| true), 10.0);
        assert_eq!(drawn.len(), 2, "the blast has played");
        assert_eq!(drawn[0].center[2], 1.0);
    }

    #[test]
    fn pulses_lay_over_the_screen_and_end() {
        let mut pulses = ScreenPulses::default();
        pulses.playing.push((ScreenPulse::Hit, 1.0, 1.0));
        pulses.playing.push((ScreenPulse::Glitch, 1.0, 1.0));
        let calm = ScreenDistortion::default();
        let hit = pulses.over(calm, 1.05);
        assert!(hit.lens > calm.lens && hit.fringe > 0.0 && hit.glitch > 0.0);
        assert_eq!(pulses.over(calm, 3.0), calm);
        pulses.prune(3.0);
        assert!(pulses.playing.is_empty());
    }
}
