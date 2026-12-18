//! Decals: a picture laid onto whatever stands in a box, a scorch mark on a
//! wall, a bullet hole, a splash of mud. Each is drawn after the opaque
//! passes as the box's far faces; each pixel finds the surface behind it
//! from the depth, and where that falls inside the box the picture darkens
//! or tints what is there and may glow (`shaders/particles.slang`'s
//! `decalVertex`, `decalFragment` and `decalGlowFragment`).
//!
//! A decal is placed as an Obj with a [`Decal`], its box its Transform's
//! scale, laid along the Obj's Z. Or a Particle System leaves one where each
//! particle strikes something ([`HitDecal`]), kept in [`HitMarks`] until it
//! fades out.

use std::{collections::VecDeque, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use voxear_assets::AssetGuid;
use voxear_core::math::{Mat4, Quat, Vec3};
use voxear_ecs::{Component, World};
use voxear_scene::{Destroying, Transform, WorldTransform};

use crate::{
    effects::ParticlePictures,
    gpu::{GpuDecal, NO_TEXTURE, Push},
    graph::{FrameGraph, ImageAccess, ImageId},
    passes::{attachment, begin_rendering, bind},
    pipelines::Pipelines,
};

/// The most decals a view draws in a frame, placed and left by strikes
/// together; the nearest are kept.
pub const MAX_DECALS: usize = 1024;

/// The most marks strikes have left that are kept at once; the oldest goes
/// first.
pub const MAX_HIT_MARKS: usize = 512;

const BUILTIN: &str = "builtin:";

/// The colour a decal glows unless told otherwise: embers.
const EMBER: [f32; 3] = [1.0, 0.35, 0.08];

/// A decal's picture every project has, drawn by the shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BuiltinDecal {
    /// A ragged dark blotch, darkest in the middle: burns and blasts.
    #[default]
    Scorch,
    /// A small dark hole in a ring of chipped surface: bullet strikes.
    Hole,
    /// A blob with drops thrown out round it: mud, paint, blood.
    Splat,
    /// Thin dark cracks out from a middle: a heavy blow on stone or glass.
    Crack,
}

impl BuiltinDecal {
    pub const ALL: [Self; 4] = [Self::Scorch, Self::Hole, Self::Splat, Self::Crack];

    /// As the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Scorch => "Scorch",
            Self::Hole => "Hole",
            Self::Splat => "Splat",
            Self::Crack => "Crack",
        }
    }

    /// As a file names it: `builtin:scorch`.
    pub fn reference(self) -> String {
        format!("{BUILTIN}{}", self.name().to_lowercase())
    }

    fn index(self) -> u32 {
        Self::ALL.iter().position(|decal| *decal == self).unwrap_or(0) as u32
    }
}

/// A decal's picture: one built in, or one of the project's pictures, whose
/// colour tints what it lies on and whose alpha says where. A file writes
/// it as `builtin:scorch` or as the picture's GUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum DecalPicture {
    Builtin(BuiltinDecal),
    Asset(AssetGuid),
}

impl Default for DecalPicture {
    fn default() -> Self {
        Self::Builtin(BuiltinDecal::Scorch)
    }
}

impl fmt::Display for DecalPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(decal) => f.write_str(&decal.reference()),
            Self::Asset(guid) => write!(f, "{guid}"),
        }
    }
}

impl FromStr for DecalPicture {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        if text.starts_with(BUILTIN) {
            let names: Vec<String> = BuiltinDecal::ALL.iter().map(|decal| decal.reference()).collect();
            let found = BuiltinDecal::ALL.into_iter().find(|decal| decal.reference() == text);
            return found
                .map(Self::Builtin)
                .ok_or_else(|| format!("{text} is not a built-in decal; they are {}", names.join(", ")));
        }
        text.parse().map(Self::Asset).map_err(|_| format!("{text} is not a picture's GUID"))
    }
}

impl TryFrom<String> for DecalPicture {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<DecalPicture> for String {
    fn from(picture: DecalPicture) -> Self {
        picture.to_string()
    }
}

impl DecalPicture {
    /// The project's picture it is, for whoever loads pictures.
    pub fn asset(self) -> Option<AssetGuid> {
        match self {
            Self::Asset(guid) => Some(guid),
            Self::Builtin(_) => None,
        }
    }
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_smooth(pixels: &u32) -> bool {
    *pixels == 0
}

/// A picture laid onto whatever stands in its Obj's box: the Transform's
/// scale is how wide, how high and how deep, and the picture is laid along
/// the Obj's Z onto every surface inside, faded on those turned away.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Decal {
    pub picture: DecalPicture,
    /// What it tints what it lies on: black darkens, white leaves it be.
    pub color: [f32; 3],
    /// How much it shows, 0 to 1.
    pub opacity: f32,
    /// How brightly it glows over what it lies on, as a hot scorch does: 0
    /// for none; and the colour it glows.
    #[serde(skip_serializing_if = "is_zero")]
    pub glow: f32,
    pub glow_color: [f32; 3],
    /// How much it fades on surfaces turned away from its Z: 0 lays it on
    /// all alike, 1 fades it out on a surface turned side-on.
    pub angle_fade: f32,
    /// Drawn in this many square pixels across, as block textures are, so
    /// a mark on a block world matches its blocks; 0 for smooth.
    #[serde(skip_serializing_if = "is_smooth")]
    pub pixels: u32,
}

impl Default for Decal {
    fn default() -> Self {
        Self {
            picture: DecalPicture::default(),
            color: [0.05, 0.04, 0.035],
            opacity: 1.0,
            glow: 0.0,
            glow_color: EMBER,
            angle_fade: 0.5,
            pixels: 0,
        }
    }
}

impl Component for Decal {}

/// The mark a Particle System leaves where each of its particles strikes
/// something, laid along the surface it struck and faded out over its life.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HitDecal {
    pub picture: DecalPicture,
    pub color: [f32; 3],
    pub opacity: f32,
    /// How brightly each glows as it is left, cooling over the first fifth
    /// of its life; and the colour it glows.
    #[serde(skip_serializing_if = "is_zero")]
    pub glow: f32,
    pub glow_color: [f32; 3],
    /// How wide each mark is, in metres, `[least, most]`.
    pub size: [f32; 2],
    /// How long each lasts, in seconds, the last fifth of it fading.
    pub life: f32,
    /// The share of strikes that leave one, 0 to 1.
    pub chance: f32,
    /// The least speed a particle strikes at, in metres a second, to leave
    /// one: so a particle rolling to rest leaves no trail of them.
    pub least_speed: f32,
    /// Drawn in this many square pixels across; 0 for smooth.
    #[serde(skip_serializing_if = "is_smooth")]
    pub pixels: u32,
}

impl Default for HitDecal {
    fn default() -> Self {
        Self {
            picture: DecalPicture::default(),
            color: [0.05, 0.04, 0.035],
            opacity: 1.0,
            glow: 0.0,
            glow_color: EMBER,
            size: [0.3, 0.5],
            life: 20.0,
            chance: 1.0,
            least_speed: 1.0,
            pixels: 0,
        }
    }
}

/// A mark a strike left: where, which way the surface faced, how wide and
/// turned, when it was left and how it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitMark {
    pub at: Vec3,
    pub normal: Vec3,
    pub size: f32,
    pub turn: f32,
    pub born: f32,
    pub look: HitDecal,
}

impl HitMark {
    /// How much it shows at `now`, fading over the last fifth of its life;
    /// none once over.
    pub fn shown(&self, now: f32) -> f32 {
        let left = self.born + self.look.life - now;
        (left / (self.look.life * 0.2).max(1e-3)).clamp(0.0, 1.0)
    }

    /// How much of its glow is left at `now`, cooling over the first fifth
    /// of its life.
    pub fn heat(&self, now: f32) -> f32 {
        (1.0 - (now - self.born) / (self.look.life * 0.2).max(1e-3)).clamp(0.0, 1.0)
    }

    /// Its box: as wide as it is each way across the surface and half that
    /// deep, half in front of it and half behind, laid along `normal`.
    fn model(&self) -> Mat4 {
        let normal = self.normal.normalize_or(Vec3::Y);
        let towards = Quat::from_rotation_arc(Vec3::Z, -normal) * Quat::from_rotation_z(self.turn);
        Mat4::from_scale_rotation_translation(Vec3::new(self.size, self.size, self.size * 0.5), towards, self.at)
    }
}

/// The marks strikes have left that have not faded yet, the oldest first: a
/// resource of the world, kept by the engine as strikes are read back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitMarks(pub VecDeque<HitMark>);

impl HitMarks {
    /// Adds a mark, dropping the oldest past [`MAX_HIT_MARKS`].
    pub fn push(&mut self, mark: HitMark) {
        if self.0.len() >= MAX_HIT_MARKS {
            self.0.pop_front();
        }
        self.0.push_back(mark);
    }

    /// Lets go of those faded out by `now`.
    pub fn fade(&mut self, now: f32) {
        self.0.retain(|mark| mark.shown(now) > 0.0);
    }
}

/// How a decal looks, wherever it is: its picture, colour and opacity, how
/// brightly it glows and in what colour, and how much it fades on surfaces
/// turned away.
#[derive(Clone, Copy, Debug)]
struct Look {
    picture: DecalPicture,
    color: [f32; 3],
    opacity: f32,
    glow: f32,
    glow_color: [f32; 3],
    angle_fade: f32,
    pixels: u32,
}

/// A decal's look for the GPU, its picture looked up among `pictures`; none
/// for a picture not loaded yet, rather than drawing it as another.
fn gpu(model: Mat4, look: Look, pictures: Option<&ParticlePictures>) -> Option<GpuDecal> {
    let (picture, builtin) = match look.picture {
        DecalPicture::Builtin(decal) => (NO_TEXTURE, decal.index()),
        DecalPicture::Asset(guid) => (pictures?.0.get(&guid)?.0, 0),
    };
    let glow = look.glow.max(0.0);
    let [r, g, b] = look.glow_color;
    Some(GpuDecal {
        model: model.to_cols_array_2d(),
        inverse: model.inverse().to_cols_array_2d(),
        color: [look.color[0], look.color[1], look.color[2], look.opacity.clamp(0.0, 1.0)],
        glow: [r * glow, g * glow, b * glow, look.angle_fade.clamp(0.0, 1.0)],
        picture,
        builtin,
        pixels: look.pixels.min(256),
        _pad: 0,
    })
}

/// The decals `camera` sees at `now`, the placed ones and the marks strikes
/// left, the nearest [`MAX_DECALS`] of them; and whether any glows.
pub(crate) fn gather(world: &World, camera: Vec3, now: f32) -> (Vec<GpuDecal>, bool) {
    let pictures = world.resource::<ParticlePictures>();
    let mut found: Vec<(f32, GpuDecal)> = Vec::new();
    let query = world.query_ref::<(&Decal, &Transform, Option<&WorldTransform>)>();
    for (decal, transform, at) in query.without::<Destroying>() {
        let model = at.map_or_else(|| transform.matrix(), |w| w.0);
        if model.determinant().abs() < 1e-9 || decal.opacity <= 0.0 {
            continue;
        }
        let look = Look {
            picture: decal.picture,
            color: decal.color,
            opacity: decal.opacity,
            glow: decal.glow,
            glow_color: decal.glow_color,
            angle_fade: decal.angle_fade,
            pixels: decal.pixels,
        };
        found.extend(gpu(model, look, pictures).map(|gpu| (model.w_axis.truncate().distance_squared(camera), gpu)));
    }
    for mark in world.resource::<HitMarks>().into_iter().flat_map(|marks| marks.0.iter()) {
        let shown = mark.shown(now);
        if shown <= 0.0 {
            continue;
        }
        let HitDecal { picture, color, opacity, glow, glow_color, pixels, .. } = mark.look;
        let (opacity, glow) = (opacity * shown, glow * mark.heat(now));
        let look = Look { picture, color, opacity, glow, glow_color, angle_fade: 0.5, pixels };
        found.extend(gpu(mark.model(), look, pictures).map(|gpu| (mark.at.distance_squared(camera), gpu)));
    }
    if found.len() > MAX_DECALS {
        found.select_nth_unstable_by(MAX_DECALS, |a, b| a.0.total_cmp(&b.0));
        found.truncate(MAX_DECALS);
    }
    let glows = found.iter().any(|(_, decal)| decal.glow[..3].iter().any(|&glow| glow > 0.0));
    (found.into_iter().map(|(_, decal)| decal).collect(), glows)
}

/// **Decals**: each of `count` decals' boxes drawn over `hdr` after the
/// opaque passes, darkening and tinting what lies inside; then those that
/// glow again, adding their glow.
pub(crate) fn record(
    fg: &mut FrameGraph<'_>,
    (pipelines, push): (Pipelines, Push),
    (count, glows): (u32, bool),
    (hdr, depth): (ImageId, ImageId),
    extent: voxear_rhi::vk::Extent2D,
) {
    use voxear_rhi::vk;
    if count == 0 {
        return;
    }
    let images = [(hdr, ImageAccess::ColorAttachment), (depth, ImageAccess::Sampled)];
    let push = Push { textures: [fg.texture(depth).0, NO_TEXTURE, 0, 0], max_draws: count, ..push };
    fg.add_pass("Decals", &images, &[], move |ctx| {
        let color = [attachment(ctx.view(hdr), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, None)];
        begin_rendering(ctx, extent, &color, None);
        bind(ctx, pipelines.decals, vk::PipelineBindPoint::GRAPHICS, &push);
        unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 36, count, 0, 0) };
        if glows {
            bind(ctx, pipelines.decal_glow, vk::PipelineBindPoint::GRAPHICS, &push);
            unsafe { ctx.gpu.device.cmd_draw(ctx.cmd, 36, count, 0, 0) };
        }
        unsafe { ctx.gpu.device.cmd_end_rendering(ctx.cmd) };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decal_picture_reads_back_as_written() {
        for decal in BuiltinDecal::ALL {
            let picture = DecalPicture::Builtin(decal);
            assert_eq!(picture.to_string().parse::<DecalPicture>(), Ok(picture));
        }
        assert!("builtin:smudge".parse::<DecalPicture>().unwrap_err().contains("builtin:scorch"));
    }

    #[test]
    fn a_mark_fades_over_the_last_fifth_of_its_life_and_the_oldest_goes_first() {
        let look = HitDecal { life: 10.0, ..HitDecal::default() };
        let mark = HitMark { at: Vec3::ZERO, normal: Vec3::Y, size: 1.0, turn: 0.0, born: 0.0, look };
        assert_eq!(mark.shown(5.0), 1.0);
        assert!((mark.shown(9.0) - 0.5).abs() < 1e-5);
        assert_eq!(mark.shown(10.0), 0.0);
        let mut marks = HitMarks::default();
        for born in 0..MAX_HIT_MARKS + 3 {
            marks.push(HitMark { born: born as f32, ..mark });
        }
        assert_eq!(marks.0.len(), MAX_HIT_MARKS);
        assert_eq!(marks.0[0].born, 3.0);
        marks.fade(100.0);
        assert!(marks.0.iter().all(|mark| mark.born > 90.0));
    }

    #[test]
    fn a_marks_box_lies_along_the_surface_it_struck() {
        let mark = HitMark {
            at: Vec3::new(1.0, 2.0, 3.0),
            normal: Vec3::X,
            size: 0.4,
            turn: 0.3,
            born: 0.0,
            look: HitDecal::default(),
        };
        let model = mark.model();
        // Its Z points into the surface, and its middle is where the strike was.
        assert!(model.transform_vector3(Vec3::Z).normalize().abs_diff_eq(-Vec3::X, 1e-5));
        assert!(model.transform_point3(Vec3::ZERO).abs_diff_eq(mark.at, 1e-5));
        assert!((model.transform_vector3(Vec3::X).length() - 0.4).abs() < 1e-5);
    }
}
