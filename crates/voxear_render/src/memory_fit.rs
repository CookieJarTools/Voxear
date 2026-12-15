//! Fitting what is drawn to the GPU's memory. When an allocation fails for
//! want of memory, the renderer cuts one thing at a time, always in the
//! same order, and the frame is drawn again:
//!
//! 1. endless Voxel Volumes' rings, smaller then fewer, down to one each;
//! 2. shadows and probes: the sun's shadows as cascades, lamps' in the
//!    atlas, and no probe GI;
//! 3. the render scale, a quarter at a time down to a half;
//! 4. what does not fit then goes in the computer's memory, which the GPU
//!    reads more slowly, in place of the GPU's own.
//!
//! Past those, with the computer's memory full too, it fails with a message
//! saying what it cut.

use crate::{LampShadows, SunShadows, ViewOptions, scene::ExtractedFrame};

/// The render scale cut to at most.
pub const LEAST_SCALE: f32 = 0.5;
/// How much the render scale is cut by each time.
const SCALE_STEP: f32 = 0.25;

/// What has been cut to fit the GPU's memory, after the voxel world's rings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryFit {
    /// Shadows and probes are cut: cascades for the sun, the atlas for
    /// lamps, and no probe GI.
    pub shadows: bool,
    /// The most each view is drawn at, as a share of its size.
    pub scale: f32,
    /// What does not fit in the GPU's own memory goes in the computer's.
    pub spill: bool,
}

impl Default for MemoryFit {
    fn default() -> Self {
        Self { shadows: false, scale: 1.0, spill: false }
    }
}

/// The GPU's memory as the renderer takes it, as the stats, Project
/// Settings and `gpu_memory.get` show it; also kept as a world resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryUse {
    pub budget: voxear_rhi::MemoryBudget,
    /// Bytes the voxel world's buffers hold.
    pub voxel_world: u64,
    /// Bytes the meshes' shared space holds, which grows as meshes arrive.
    pub meshes: u64,
    /// What has been cut to fit, in the order cut.
    pub cuts: Vec<String>,
}

impl MemoryUse {
    /// The whole GPU's use against its budget, as `4.3 / 6.1 GB`, short
    /// enough for the stats panel.
    pub fn describe_gpu_short(&self) -> String {
        let gb = |bytes: u64| bytes as f64 / f64::from(1u32 << 30);
        format!("{:.1} / {:.1} GB", gb(self.budget.used), gb(self.budget.budget))
    }

    /// The same, with `capped` after it under a cap, what spilled into the
    /// computer's memory, and how many other Voxear windows share the GPU.
    pub fn describe_gpu(&self) -> String {
        let capped = if self.budget.capped { " capped" } else { "" };
        let spilled = match self.budget.spilled {
            0 => String::new(),
            bytes => format!(", {} MB in the computer's memory", bytes >> 20),
        };
        let others = match self.budget.others {
            0 => String::new(),
            1 => ", shared with another Voxear window".to_string(),
            count => format!(", shared with {count} other Voxear windows"),
        };
        format!("{}{capped}{spilled}{others}", self.describe_gpu_short())
    }

    /// The voxel world's share, as `2.5 GB`.
    pub fn describe_voxels(&self) -> String {
        format!("{:.2} GB", self.voxel_world as f64 / f64::from(1u32 << 30))
    }
}

/// The next step of what is cut after the voxel world's rings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Shadows,
    Scale(f32),
    Spill,
}

impl MemoryFit {
    /// The next thing to cut, or none where everything is cut already.
    pub fn next(&self) -> Option<Cut> {
        match (self.shadows, self.scale) {
            (false, _) => Some(Cut::Shadows),
            (true, scale) if scale > LEAST_SCALE => Some(Cut::Scale((scale - SCALE_STEP).max(LEAST_SCALE))),
            _ if !self.spill => Some(Cut::Spill),
            _ => None,
        }
    }

    /// Cuts `cut`, giving what was cut, for the Console.
    pub fn cut(&mut self, cut: Cut) -> String {
        match cut {
            Cut::Shadows => {
                self.shadows = true;
                "shadows as cascades and the lamps' atlas, and no probe GI".to_string()
            }
            Cut::Scale(scale) => {
                self.scale = scale;
                format!("render scale at most {scale}")
            }
            Cut::Spill => {
                self.spill = true;
                "what does not fit in the computer's memory, slower to draw from".to_string()
            }
        }
    }

    /// Whether anything is cut.
    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    /// A view's options with what is cut laid over them.
    pub(crate) fn options(&self, options: &ViewOptions) -> ViewOptions {
        let mut options = *options;
        if self.shadows {
            options.sun_shadows = Some(SunShadows::Cascades);
            options.lamp_shadows = Some(LampShadows::Atlas);
        }
        options.most_scale = options.most_scale.min(self.scale);
        options
    }

    /// What is cut of the scene as extracted: its probe GI.
    pub(crate) fn extracted(&self, extracted: &mut ExtractedFrame) {
        if self.shadows && extracted.post.global_illumination.source.uses_probes() {
            extracted.post.global_illumination.enabled = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_go_in_order_and_end() {
        let mut fit = MemoryFit::default();
        let mut cuts = Vec::new();
        while let Some(cut) = fit.next() {
            cuts.push(cut);
            fit.cut(cut);
        }
        assert_eq!(cuts, vec![Cut::Shadows, Cut::Scale(0.75), Cut::Scale(0.5), Cut::Spill]);
        assert!(fit.any());
    }
}
