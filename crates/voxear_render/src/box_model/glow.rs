//! A box model's glowing colours: every pixel and cube of a colour the
//! model marks glows, as bright as its strength says, steady or moving as
//! a material's emission does (see [`Glow`]).
//!
//! In the file each glowing colour is named as `[tints]` names them, with
//! its strength alone or with how it moves:
//!
//! ```toml
//! [glow]
//! ff8c1a = 4.0
//! ffb347 = { strength = 6.0, glow = "breathe", speed = 0.5 }
//! ```
//!
//! The model is drawn with an emissive texture laid out as its own is, the
//! sheet with the palette under it: each glowing pixel its colour times its
//! share of the brightest strength, which the material's emission is, and
//! in its alpha the group of colours that move alike, whose motion the
//! material keeps among its properties (see `shaders/glow.slang`).

use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{BoxModel, Sheet, voxels};
use crate::{Glow, MATERIAL_PROPERTIES, texture_codec::srgb_to_linear};

/// The most a colour glows: this many times as bright as itself.
pub const MOST_GLOW: f32 = 64.0;

/// How a colour of a box model glows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxGlow {
    /// How bright: 1 as bright as the colour itself.
    pub strength: f32,
    /// How it moves: steady, or pulsing, breathing or flickering.
    pub glow: Glow,
    /// How many times a second it goes round, when it moves.
    pub speed: f32,
}

impl BoxGlow {
    /// A steady glow `strength` times as bright as the colour.
    pub fn steady(strength: f32) -> Self {
        Self { strength, glow: Glow::Steady, speed: 1.0 }
    }

    /// The same glow within the bounds a model keeps.
    fn held(self) -> Self {
        let strength = if self.strength.is_finite() { self.strength.clamp(0.0, MOST_GLOW) } else { 0.0 };
        let speed = if self.speed.is_finite() { self.speed.clamp(0.0, 100.0) } else { 1.0 };
        Self { strength, speed, ..self }
    }
}

impl Default for BoxGlow {
    fn default() -> Self {
        Self::steady(1.0)
    }
}

/// A glowing colour as the file has it: its strength alone for a steady
/// glow, or with how it moves.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum FileGlow {
    Strength(f32),
    Moving {
        strength: f32,
        #[serde(default)]
        glow: Glow,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        speed: f32,
    },
}

fn one() -> f32 {
    1.0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

/// The glowing colours as the file names them.
pub(super) fn read(file: BTreeMap<String, FileGlow>) -> Result<BTreeMap<[u8; 3], BoxGlow>> {
    let mut glows = BTreeMap::new();
    for (color, glow) in file {
        let [r, g, b, _] = voxels::text_color(&color).with_context(|| format!("the glow of {color}"))?;
        let glow = match glow {
            FileGlow::Strength(strength) => BoxGlow::steady(strength),
            FileGlow::Moving { strength, glow, speed } => BoxGlow { strength, glow, speed },
        };
        ensure!(glow.strength.is_finite(), "{color} glows {}", glow.strength);
        glows.insert([r, g, b], glow.held());
    }
    Ok(glows)
}

/// The glowing colours as the file has them.
pub(super) fn write(glows: &BTreeMap<[u8; 3], BoxGlow>) -> BTreeMap<String, FileGlow> {
    let named = glows.iter().map(|(&[r, g, b], glow)| {
        let file = match glow.glow {
            Glow::Steady => FileGlow::Strength(glow.strength),
            moving => FileGlow::Moving { strength: glow.strength, glow: moving, speed: glow.speed },
        };
        (voxels::color_text([r, g, b, 255]), file)
    });
    named.collect()
}

/// What a box model's material glows with: its emissive texture, how
/// bright its brightest colour is, and each group of colours' motion and
/// speed, which the first, the steady one, leaves out.
#[derive(Clone, Debug, PartialEq)]
pub struct GlowLook {
    pub texture: Sheet,
    pub brightest: f32,
    pub properties: [[f32; 4]; MATERIAL_PROPERTIES],
}

/// How far apart groups stand in the emissive texture's alpha, so a group
/// read where pixels meet rounds to one of them.
const GROUP_STEP: u32 = 255 / (MATERIAL_PROPERTIES as u32 - 1);

impl BoxModel {
    /// How a colour glows; none for one that does not.
    pub fn glow_of(&self, [r, g, b, _]: [u8; 4]) -> Option<BoxGlow> {
        self.glows.get(&[r, g, b]).copied()
    }

    /// Has a colour glow, or none. A glowing colour keeps its own colour
    /// under an Obj's tints unless it was given a tint of its own; one that
    /// stops glowing takes the first again unless it was given another.
    pub fn set_glow_of(&mut self, color: [u8; 4], glow: Option<BoxGlow>) {
        let [r, g, b, _] = color;
        let given = self.tints.get(&[r, g, b]).copied();
        match glow.map(BoxGlow::held).filter(|glow| glow.strength > 0.0) {
            Some(glow) => drop(self.glows.insert([r, g, b], glow)),
            None => drop(self.glows.remove(&[r, g, b])),
        }
        // The tint it was given, kept as plainly as its default now allows.
        if let Some(tint) = given {
            self.set_tint_of(color, tint);
        }
    }

    /// Whether any of its colours glows.
    pub fn glows(&self) -> bool {
        self.glows.values().any(|glow| glow.strength > 0.0)
    }

    /// Whether a cube of the palette's `cell` glows.
    pub(super) fn cell_glows(&self, cell: u8) -> bool {
        cell != 0 && self.glow_of(self.voxel_color(cell)).is_some()
    }

    /// The emissive texture and what the material glows with, where any
    /// colour glows: black where a pixel does not.
    pub fn glow_look(&self) -> Option<GlowLook> {
        let brightest = self.glows.values().map(|glow| glow.strength).fold(0.0f32, f32::max);
        if brightest <= 0.0 {
            return None;
        }
        // Colours that move alike share a group; steady ones the first. Past the last, the last is shared.
        let mut properties = [[0.0; 4]; MATERIAL_PROPERTIES];
        let mut groups: Vec<(Glow, u32)> = Vec::new();
        let mut group_of = |glow: &BoxGlow| -> u32 {
            if glow.glow == Glow::Steady {
                return 0;
            }
            let key = (glow.glow, glow.speed.to_bits());
            if let Some(at) = groups.iter().position(|seen| *seen == key) {
                return at as u32 + 1;
            }
            if groups.len() + 1 < MATERIAL_PROPERTIES {
                groups.push(key);
                properties[groups.len()] = [glow.glow as u32 as f32, glow.speed, 0.0, 0.0];
            }
            groups.len() as u32
        };
        let glowing: BTreeMap<[u8; 3], [u8; 4]> = self
            .glows
            .iter()
            .map(|(&color, glow)| {
                let share = glow.strength / brightest;
                let lit = color.map(|part| linear_to_srgb(srgb_to_linear(f32::from(part) / 255.0) * share));
                (color, [lit[0], lit[1], lit[2], (group_of(glow) * GROUP_STEP) as u8])
            })
            .collect();
        let mut texture = self.texture();
        for pixel in texture.rgba.chunks_exact_mut(4) {
            let found = (pixel[3] >= 128).then(|| glowing.get(&[pixel[0], pixel[1], pixel[2]])).flatten();
            pixel.copy_from_slice(&found.copied().unwrap_or([0; 4]));
        }
        Some(GlowLook { texture, brightest, properties })
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let srgb = if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (srgb * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TintSlot;

    fn lamp() -> BoxModel {
        let mut model = BoxModel { sheet: Sheet::filled(4, 4, [40, 40, 40, 255]), ..BoxModel::default() };
        model.sheet.set(1, 1, [255, 140, 26, 255]);
        model.sheet.set(2, 2, [255, 179, 71, 255]);
        model.palette.push([255, 140, 26, 255]);
        model
    }

    #[test]
    fn glowing_colours_are_kept_in_the_file_as_a_strength_or_with_their_motion() {
        let mut model = lamp();
        model.set_glow_of([255, 140, 26, 255], Some(BoxGlow::steady(4.0)));
        let breathing = BoxGlow { strength: 6.0, glow: Glow::Breathe, speed: 0.5 };
        model.set_glow_of([255, 179, 71, 255], Some(breathing));
        let text = model.to_text();
        assert!(text.contains("[glow]") && text.contains("ff8c1a = 4.0"), "{text}");
        assert!(text.contains("glow = \"breathe\""), "{text}");
        let read = BoxModel::parse(&text).unwrap();
        assert_eq!(read.glows, model.glows);
        assert_eq!(read.glow_of([255, 179, 71, 255]), Some(breathing));
        let written =
            "sheet = [4, 4]\n[glow]\nff8c1a = 4.0\nffb347 = { strength = 6.0, glow = \"breathe\", speed = 0.5 }\n";
        assert_eq!(BoxModel::parse(written).unwrap().glows, model.glows, "as the manual writes it");
    }

    #[test]
    fn a_glowing_colour_keeps_its_own_colour_unless_given_a_tint() {
        let mut model = lamp();
        let orange = [255, 140, 26, 255];
        model.set_glow_of(orange, Some(BoxGlow::steady(2.0)));
        assert_eq!(model.tint_of(orange), None, "its own colour");
        assert!(model.tint_mask().is_some(), "the mask keeps it untinted");
        model.set_tint_of(orange, Some(TintSlot::First));
        let read = BoxModel::parse(&model.to_text()).unwrap();
        assert_eq!(read.tint_of(orange), Some(TintSlot::First), "tinted after all, kept in the file");
        model.set_glow_of(orange, None);
        assert_eq!(model.tint_of(orange), Some(TintSlot::First));
        assert!(model.tints.is_empty() && model.glows.is_empty());
    }

    #[test]
    fn the_emissive_texture_lights_glowing_pixels_and_cubes_alone_by_their_share() {
        let mut model = lamp();
        model.set_glow_of([255, 140, 26, 255], Some(BoxGlow::steady(2.0)));
        model.set_glow_of([255, 179, 71, 255], Some(BoxGlow { strength: 4.0, glow: Glow::Flicker, speed: 3.0 }));
        let look = model.glow_look().unwrap();
        assert_eq!(look.brightest, 4.0);
        assert_eq!(look.texture.get(0, 0), [0; 4], "plain pixels do not glow");
        assert_eq!(look.texture.get(2, 2), [255, 179, 71, GROUP_STEP as u8], "the brightest at its own colour");
        let half = look.texture.get(1, 1);
        assert!(half[0] < 255 && half[0] > 150 && half[3] == 0, "half as bright, steady: {half:?}");
        assert_eq!(look.texture.get(0, 4), half, "the palette's cube of that colour too");
        assert_eq!(look.properties[1], [Glow::Flicker as u32 as f32, 3.0, 0.0, 0.0]);
        model.set_glow_of([255, 140, 26, 255], None);
        model.set_glow_of([255, 179, 71, 255], None);
        assert!(model.glow_look().is_none());
    }

    #[test]
    fn a_glowing_cube_among_plain_ones_stays_lit_at_coarser_lods() {
        use crate::Voxels;
        use voxear_core::math::Vec3;
        let palette = vec![[90, 30, 30, 255], [110, 60, 20, 255]];
        let mut model =
            BoxModel { pixels_per_block: 8.0, sheet: Sheet::filled(8, 8, [0; 4]), palette, ..BoxModel::default() };
        // A checker of cubes behind, so halving them saves triangles, and one glowing cube in front.
        let mut cubes = Voxels::filled([8, 8, 2], 1);
        for (x, y) in (0..8).flat_map(|x| (0..8).map(move |y| (x, y))).filter(|(x, y)| (x + y) % 2 == 0) {
            cubes.set([8, 8, 2], [x, y, 0], 0);
        }
        cubes.set([8, 8, 2], [3, 3, 1], 2);
        let body = model.add_bone("Body", None, Vec3::ZERO);
        model.add_box(body, Vec3::new(-4.0, 0.0, -1.0), [8, 8, 2], [0, 0]).voxels = Some(cubes);
        model.set_glow_of([110, 60, 20, 255], Some(BoxGlow::steady(4.0)));
        let prepared = model.prepared("Glow.boxmodel");
        let (mesh, lods) = &prepared.meshes[0];
        assert!(lods.len() > 1, "coarser LODs, {}", lods.len());
        // The glowing colour's pixel of the texture, the palette's second under the sheet, which a lit cube's faces
        // point at, at the coarsest LOD.
        let texture = model.texture();
        let lit = [1.5 / texture.width as f32, 8.5 / texture.height as f32];
        let coarsest = lods.last().unwrap();
        let glowing = coarsest.indices.iter().any(|&index| {
            let uv = mesh.vertices[index as usize].uv;
            (uv[0] - lit[0]).abs() < 1e-3 && (uv[1] - lit[1]).abs() < 1e-3
        });
        assert!(glowing, "the glowing cube stays at the coarsest LOD");
    }
}
