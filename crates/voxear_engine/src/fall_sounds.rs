//! The roar of waterfalls in worlds of blocks: a loop at the foot of each
//! of the falls nearest the listener, louder the taller and wider the fall,
//! heard from where it lands and fading with distance. Falls side by side
//! are one, as their splash is (`voxear_render::fall_feet`).
//!
//! The sound is made here, from filtered noise, once, on a thread of its
//! own the first time a fall is near: nothing ships for it. How loud it is
//! is the Storms component's **Sounds**, as the weather's are.

use std::sync::{Arc, OnceLock};

use voxear_core::math::Vec3;
use voxear_ecs::World;

use crate::audio::{Audio, Bus, Distance, Sound, VoiceId, VoiceParams};
use crate::storm_sounds::{Low, Maker, Noise, stereo};

/// How long the loop is, in seconds.
const FALL_LOOP: f32 = 6.0;
/// The most falls heard at once, the nearest, and how far off one is, in
/// metres.
pub const HEARD_FALLS: usize = 4;
pub const FALL_REACH: f32 = 48.0;
/// How fast a fall's voice comes up to how loud it should be, and dies
/// away, in seconds.
const EASE: f32 = 0.6;
/// Quieter than this, a voice is stopped.
const SILENT: f32 = 0.002;
/// How near a foot must be to where a voice plays to be heard by that
/// voice, in metres: a fall moves only as blocks change.
const SAME_FOOT: f32 = 1.5;

static MADE: OnceLock<Arc<Sound>> = OnceLock::new();

/// The sound, once made: the first ask starts it on a thread of its own,
/// and it is there a moment later.
fn made() -> Option<&'static Arc<Sound>> {
    static STARTED: std::sync::Once = std::sync::Once::new();
    if let Some(made) = MADE.get() {
        return Some(made);
    }
    STARTED.call_once(|| {
        let making = std::thread::Builder::new().name("Fall sound".into()).spawn(|| {
            made_now();
        });
        if let Err(error) = making {
            tracing::warn!(target: "audio", "the waterfalls' sound is made in a frame: {error}");
            made_now();
        }
    });
    MADE.get()
}

fn made_now() -> &'static Arc<Sound> {
    MADE.get_or_init(|| Arc::new(stereo(FALL_LOOP, true, Fall::default())))
}

/// A fall: a deep steady roar of water striking water, a wide hiss of
/// spray over it, and the rush flickering a little as the water breaks up.
#[derive(Clone, Copy, Default)]
struct Fall {
    roar: Low,
    deep: Low,
    spray: Low,
    under: Low,
    flicker: Low,
}

impl Maker for Fall {
    fn sample(&mut self, noise: &mut Noise, t: f32) -> f32 {
        let white = noise.next();
        let tau = std::f32::consts::TAU;
        let low = self.deep.run(self.roar.run(white, 700.0), 180.0);
        let hiss = self.spray.run(white, 6000.0) - self.under.run(white, 800.0);
        // The rush breaking up, a whole number of times round the loop so it has no seam.
        let flutter = self.flicker.run(noise.next(), 12.0) * 4.0;
        let swell = 0.85 + 0.1 * (tau * t * 3.0 / FALL_LOOP).sin() + flutter.clamp(-0.1, 0.1);
        ((low * 2.6 + hiss * 0.45) * swell).clamp(-1.0, 1.0)
    }
}

/// How loud a fall `high` metres tall and `size` across where it lands is
/// heard at its foot, before distance: 1 for a fall eight metres tall and
/// two wide, a trickle a block tall much less.
pub fn loudness(high: f32, size: [f32; 2]) -> f32 {
    let tall = (high / 8.0).clamp(0.0, 1.0);
    let wide = ((size[0] + size[1]) / 4.0).clamp(0.25, 1.5);
    (0.25 + 0.75 * tall) * wide
}

/// One fall's voice: where it plays, and how loud now.
#[derive(Clone, Copy, Debug)]
struct Heard {
    voice: VoiceId,
    at: Vec3,
    volume: f32,
    wanted: f32,
}

/// The falls' voices, kept by the game's sound.
#[derive(Default)]
pub struct FallSounds {
    heard: Vec<Heard>,
}

impl FallSounds {
    /// Each frame the game runs: a voice at the foot of each of the falls
    /// nearest the listener, brought towards how loud it should be, and
    /// those no longer near dying away.
    pub fn update(&mut self, audio: &mut Audio, world: &World, dt: f32) {
        let Some(listener) = crate::audio::listener(world) else {
            self.quiet(audio);
            return;
        };
        let volume = crate::storms::rules(world).sounds.clamp(0.0, 1.0);
        let mut feet = voxear_render::fall_feet(world, listener.position);
        feet.retain(|foot| foot.at.distance(listener.position) <= FALL_REACH);
        feet.truncate(HEARD_FALLS);
        if feet.is_empty() && self.heard.is_empty() {
            return;
        }
        let Some(sound) = made() else { return };
        for heard in &mut self.heard {
            heard.wanted = 0.0;
        }
        for foot in &feet {
            let wanted = loudness(foot.high, foot.size) * volume;
            let near = self.heard.iter_mut().find(|heard| heard.at.distance(foot.at) <= SAME_FOOT);
            match near {
                Some(heard) => (heard.at, heard.wanted) = (foot.at, wanted),
                None => self.heard.push(Heard { voice: 0, at: foot.at, volume: 0.0, wanted }),
            }
        }
        let ease = (dt / EASE).min(1.0);
        for heard in &mut self.heard {
            heard.volume += (heard.wanted - heard.volume) * ease;
            if heard.volume <= SILENT && heard.wanted <= SILENT {
                if heard.voice != 0 {
                    audio.stop(heard.voice);
                }
                heard.voice = 0;
                continue;
            }
            if heard.voice == 0 || !audio.exists(heard.voice) {
                // Heard from a few metres round it as loud as it is, then fading out to the reach.
                let distance = Distance { min: 3.0, max: FALL_REACH };
                let params = VoiceParams {
                    volume: heard.volume,
                    looping: true,
                    bus: Bus::Effects,
                    spatial: Some((heard.at, distance)),
                    ..VoiceParams::default()
                };
                heard.voice = audio.play(sound, params);
            }
            audio.set_volume(heard.voice, heard.volume);
            audio.set_position(heard.voice, heard.at);
        }
        self.heard.retain(|heard| heard.voice != 0);
    }

    /// Stops every voice.
    pub fn quiet(&mut self, audio: &mut Audio) {
        for heard in &self.heard {
            if heard.voice != 0 {
                audio.stop(heard.voice);
            }
        }
        self.heard.clear();
    }

    /// The falls' voices playing, each with where it plays.
    pub fn voices(&self) -> Vec<(VoiceId, Vec3)> {
        self.heard.iter().map(|heard| (heard.voice, heard.at)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_falls_roar_loops_without_a_seam_and_is_louder_the_taller_and_wider_it_is() {
        let sound = made_now();
        let samples = sound.samples().expect("made from samples");
        let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        assert!(rms > 0.02 && rms < 0.6, "{rms}");
        let biggest =
            samples.chunks(2).collect::<Vec<_>>().windows(2).map(|w| (w[0][0] - w[1][0]).abs()).fold(0.0, f32::max);
        let seam = (samples[samples.len() - 2] - samples[0]).abs();
        assert!(seam <= biggest, "round the loop {seam} against {biggest}");
        assert!(loudness(8.0, [2.0, 1.0]) > loudness(2.0, [2.0, 1.0]));
        assert!(loudness(4.0, [4.0, 1.0]) > loudness(4.0, [1.0, 1.0]));
        assert!(loudness(1.0, [1.0, 1.0]) < 0.4, "a trickle is quiet");
    }

    #[test]
    fn the_nearest_falls_are_heard_from_their_feet_and_die_away_once_the_listener_walks_off() {
        use voxear_scene::Transform;
        use voxear_terrain::blocks::{BlockFaces, BlockMap, BlockWorld, flow::Water};
        // A pool a block deep on a floor, and water falling into it from eight blocks up.
        let mut map = BlockMap::default();
        for z in 0..12 {
            for x in 0..12 {
                map.set([x, 0, z], 1);
                map.set([x, 1, z], 2);
            }
        }
        for y in 2..10 {
            map.set_cell([5, y, 5], 2, Water::Falling.fill());
        }
        let faces = [BlockFaces::default(), BlockFaces::new(1, 1, 1), BlockFaces::water(5)];
        let mut world = World::new();
        world.spawn((BlockWorld::new(map, &faces, 1.0), Transform::default()));
        let listener = world.spawn((crate::audio::AudioListener, Transform::from_position(Vec3::new(9.0, 3.0, 9.0))));
        made_now();
        let mut audio = Audio::quiet();
        let mut sounds = FallSounds::default();
        for _ in 0..30 {
            sounds.update(&mut audio, &world, 0.1);
        }
        let voices = sounds.voices();
        assert_eq!(voices.len(), 1, "one fall");
        assert!((voices[0].1 - Vec3::new(5.5, 2.0, 5.5)).length() < 1e-4, "at its foot: {}", voices[0].1);
        assert!(audio.exists(voices[0].0));
        // Past its reach, it dies away.
        world.get_mut::<Transform>(listener).unwrap().position = Vec3::new(200.0, 3.0, 9.0);
        for _ in 0..60 {
            sounds.update(&mut audio, &world, 0.1);
        }
        assert!(sounds.voices().is_empty());
    }
}
