//! Sprites played as flipbooks: a Sprite Animator beside a Sprite Renderer,
//! and animated tiles. A flipbook plays its first sprite and those after it
//! in their sheet, or a picture cut into equal columns, a number of frames
//! a second times its speed, looping, once or back and forth.
//!
//! Nothing is written to a component as it plays: the frame each quad
//! shows is worked out from the [`SpriteClock`] as the view gathers its
//! quads, so a field of thousands of grass tufts costs a lookup each. Each
//! can start at a frame of its own, or a little later the further along X
//! it stands, so a field ripples rather than swaying in step; and the
//! level's wind can hurry them along in gusts.

use serde::{Deserialize, Serialize};
use voxear_ecs::Component;

use std::collections::HashMap;

use crate::sprites::{SpriteLook, SpriteRef};

/// How a flipbook goes through its frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipbookMode {
    /// From the first to the last, then the first again.
    #[default]
    Loop,
    /// Once through, then holding the last.
    Once,
    /// To the last and back, again and again.
    PingPong,
}

impl FlipbookMode {
    pub const ALL: [Self; 3] = [Self::Loop, Self::Once, Self::PingPong];

    pub fn label(self) -> &'static str {
        match self {
            Self::Loop => "Loop",
            Self::Once => "Once",
            Self::PingPong => "Ping-Pong",
        }
    }
}

/// How a sprite or a tile plays its frames.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flipbook {
    /// How many frames: its sprite and those after it in its sheet, or a
    /// picture's equal columns. 1 is still.
    pub frames: u32,
    /// Frames a second at speed 1.
    pub fps: f32,
    /// Multiplies the frames a second: 0 holds it, 2 plays twice as fast.
    pub speed: f32,
    pub mode: FlipbookMode,
    /// Each starts at a frame of its own, picked by where it is or which Obj it is, so many of them never play
    /// in step.
    pub random_start: bool,
    /// Seconds later it plays for each metre further along X, so a field
    /// of them shows a wave going across it, as wind through grass.
    pub ripple: f32,
    /// How much the level's wind hurries it: at 1, a wind of strength 1
    /// plays it twice as fast, harder in gusts.
    pub wind: f32,
}

impl Default for Flipbook {
    fn default() -> Self {
        Self { frames: 1, fps: 8.0, speed: 1.0, mode: FlipbookMode::Loop, random_start: false, ripple: 0.0, wind: 0.0 }
    }
}

/// The time flipbooks play by, a resource of the world, moved on by the
/// engine each frame: seconds since the level began, and those seconds
/// each counted by how hard the wind blew then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpriteClock {
    pub time: f32,
    pub windy_time: f32,
}

impl SpriteClock {
    /// Moves on by `delta` seconds, with the wind blowing `wind` hard.
    pub fn advance(&mut self, delta: f32, wind: f32) {
        // Kept short of where a float stops counting frames finely: a day and a bit, then round again.
        const WRAP: f32 = 100_000.0;
        self.time = (self.time + delta) % WRAP;
        self.windy_time = (self.windy_time + delta * wind.max(0.0)) % WRAP;
    }
}

impl Flipbook {
    pub fn is_still(&self) -> bool {
        self.frames <= 1
    }

    /// The frame shown `elapsed` seconds (and `windy` wind-counted seconds)
    /// after it began, for one standing at `x` along X with `seed` picking
    /// its own start.
    pub fn frame(&self, elapsed: f32, windy: f32, x: f32, seed: u64) -> u32 {
        let count = self.frames.max(1);
        if count == 1 {
            return 0;
        }
        let rate = self.fps.max(0.0) * self.speed.max(0.0);
        let mut at = (elapsed + windy * self.wind.max(0.0) - x * self.ripple) * rate;
        if self.random_start && self.mode != FlipbookMode::Once {
            at += (spread(seed) * count as f32).floor();
        }
        let step = at.floor();
        match self.mode {
            FlipbookMode::Loop => step.rem_euclid(count as f32) as u32,
            FlipbookMode::Once => step.clamp(0.0, (count - 1) as f32) as u32,
            FlipbookMode::PingPong => {
                let period = 2 * (count - 1);
                let at = step.rem_euclid(period as f32) as u32;
                if at < count { at } else { period - at }
            }
        }
    }

    /// The sprites it shows, in order, starting from `first`: the sprites
    /// after it in its sheet. A whole picture is cut into columns as it is
    /// drawn, so it is the one sprite.
    pub fn sprites(&self, first: SpriteRef) -> Vec<SpriteRef> {
        match first {
            SpriteRef::Sheet { sheet, id } => {
                (0..self.frames.clamp(1, 1024)).map(|k| SpriteRef::Sheet { sheet, id: id + k }).collect()
            }
            other => vec![other],
        }
    }
}

/// A number from 0 to 1, the same each time for the same `seed`.
fn spread(seed: u64) -> f32 {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// A cell's seed, for a tile's own start.
pub fn cell_seed(cell: [i32; 2]) -> u64 {
    (u64::from(cell[0] as u32) << 32) | u64::from(cell[1] as u32)
}

/// How frame `frame` of the flipbook starting at `first` is drawn: the
/// sheet's sprite that many after it, or that column of a whole picture
/// cut into `frames`.
pub fn frame_look(
    looks: &HashMap<SpriteRef, SpriteLook>,
    first: SpriteRef,
    frame: u32,
    frames: u32,
) -> Option<SpriteLook> {
    match first {
        SpriteRef::None => None,
        SpriteRef::Sheet { sheet, id } => looks.get(&SpriteRef::Sheet { sheet, id: id + frame }).copied(),
        SpriteRef::Picture(_) => {
            let mut look = *looks.get(&first)?;
            let width = look.rect[2] / frames.max(1) as f32;
            look.rect[0] += width * frame.min(frames.saturating_sub(1)) as f32;
            look.rect[2] = width;
            Some(look)
        }
    }
}

/// Plays the frames of its Obj's Sprite Renderer's sprite: it and the
/// sprites after it in its sheet, or its picture's columns.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpriteAnimator {
    #[serde(flatten)]
    pub flipbook: Flipbook,
    /// Off, it holds the frame it is on.
    pub playing: bool,
    /// Set to start again from the first frame; the engine clears it as it
    /// does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

impl Default for SpriteAnimator {
    fn default() -> Self {
        Self { flipbook: Flipbook { frames: 4, ..Flipbook::default() }, playing: true, restart: false }
    }
}

impl Component for SpriteAnimator {}

/// Where a Sprite Animator is in its frames, kept by the engine: the
/// clock's time it began, and the frame it holds while stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpriteAnimatorState {
    pub started: f32,
    pub windy_started: f32,
    pub held: Option<u32>,
}

impl Component for SpriteAnimatorState {}

impl SpriteAnimatorState {
    /// The frame `animator` shows now, its Obj standing at `x` with `seed`
    /// picking its own start.
    pub fn frame(&self, animator: &SpriteAnimator, clock: SpriteClock, x: f32, seed: u64) -> u32 {
        if let Some(held) = self.held {
            return held;
        }
        let elapsed = clock.time - self.started;
        let windy = clock.windy_time - self.windy_started;
        animator.flipbook.frame(elapsed, windy, x, seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(frames: u32, mode: FlipbookMode) -> Flipbook {
        Flipbook { frames, fps: 10.0, mode, ..Flipbook::default() }
    }

    #[test]
    fn a_loop_goes_round_once_ends_on_its_last_and_ping_pong_comes_back() {
        let shown = |book: Flipbook| {
            (0..10).map(|tenth| book.frame(tenth as f32 / 10.0 + 0.01, 0.0, 0.0, 0)).collect::<Vec<_>>()
        };
        assert_eq!(shown(book(4, FlipbookMode::Loop)), [0, 1, 2, 3, 0, 1, 2, 3, 0, 1]);
        assert_eq!(shown(book(4, FlipbookMode::Once)), [0, 1, 2, 3, 3, 3, 3, 3, 3, 3]);
        assert_eq!(shown(book(4, FlipbookMode::PingPong)), [0, 1, 2, 3, 2, 1, 0, 1, 2, 3]);
        assert_eq!(book(1, FlipbookMode::Loop).frame(5.0, 0.0, 0.0, 0), 0, "one frame is still");
    }

    #[test]
    fn speed_wind_and_ripple_move_it_along() {
        let still = Flipbook { speed: 0.0, ..book(4, FlipbookMode::Loop) };
        assert_eq!(still.frame(3.33, 0.0, 0.0, 0), 0);
        let fast = Flipbook { speed: 2.0, ..book(4, FlipbookMode::Loop) };
        assert_eq!(fast.frame(0.11, 0.0, 0.0, 0), 2);
        let windy = Flipbook { wind: 1.0, ..book(4, FlipbookMode::Loop) };
        assert_eq!(windy.frame(0.11, 0.1, 0.0, 0), 2, "a tenth of a second of wind adds a frame");
        let wave = Flipbook { ripple: 0.1, ..book(4, FlipbookMode::Loop) };
        assert_eq!(wave.frame(0.21, 0.0, 1.0, 0), 1, "a metre along it is a tenth of a second behind");
    }

    #[test]
    fn random_starts_differ_but_stay_put() {
        let book = Flipbook { random_start: true, ..book(8, FlipbookMode::Loop) };
        let starts: std::collections::HashSet<u32> = (0..64).map(|seed| book.frame(0.0, 0.0, 0.0, seed)).collect();
        assert!(starts.len() >= 6, "most frames are someone's start: {starts:?}");
        assert_eq!(book.frame(0.0, 0.0, 0.0, 7), book.frame(0.0, 0.0, 0.0, 7));
    }

    #[test]
    fn an_animator_reads_and_writes_its_flipbook_flat() {
        let animator = SpriteAnimator::default();
        let text = serde_json::to_string(&animator).unwrap();
        assert!(text.contains("\"fps\"") && !text.contains("restart"), "{text}");
        let read: SpriteAnimator = serde_json::from_str(r#"{ "frames": 6, "mode": "ping_pong" }"#).unwrap();
        assert_eq!((read.flipbook.frames, read.flipbook.mode, read.playing), (6, FlipbookMode::PingPong, true));
    }
}
