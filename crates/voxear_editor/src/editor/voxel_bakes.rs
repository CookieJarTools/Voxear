//! Baking an endless Voxel Volume, from its Inspector's Bake button or
//! `vox editor call voxels.bake`: every column of its rings from one out,
//! over its edits' area or one given, made and kept in the project's
//! `.voxear/VoxelColumns` a share of each frame (see
//! `voxear_render::Renderer::bake_voxel_volume`). A level loads, and a flight
//! or a jump finds its ground, as kept. A game's build takes the bake with
//! it.

use serde_json::{Value as Json, json};
use voxear_ecs::Entity;
use voxear_render::Renderer;

use super::Editor;

/// How long a Voxel Volume's edits stay as they are, its bake out of date,
/// before what they changed is baked again.
const BAKE_QUIET: std::time::Duration = std::time::Duration::from_secs(3);

/// The first ring a bake starts from when none is given: the full detail,
/// so a game makes nothing from the edits.
pub(super) const BAKE_FROM: usize = 0;

impl Editor {
    /// The endless Voxel Volume a bake is for: `asked`, or the selected Obj
    /// where it is one, or the first in the open level.
    fn bake_volume(&self, asked: Option<Entity>) -> Option<Entity> {
        let world = &self.game.engine.world;
        let endless =
            |entity: Entity| world.get::<voxear_render::VoxelVolume>(entity).is_some_and(|volume| volume.endless);
        if let Some(asked) = asked {
            return endless(asked).then_some(asked);
        }
        self.selected().filter(|&entity| endless(entity)).or_else(|| {
            let mut all: Vec<Entity> = world
                .query_ref::<(Entity, &voxear_render::VoxelVolume)>()
                .into_iter()
                .filter(|(_, volume)| volume.endless)
                .map(|(entity, _)| entity)
                .collect();
            all.sort_by_key(|entity| entity.to_bits());
            all.first().copied()
        })
    }

    /// Starts baking an endless Voxel Volume: `volume`, or the one
    /// [`Self::bake_volume`] finds, its rings from `from` out, over `area`
    /// or its edits'. Says why where it cannot.
    pub(super) fn bake_voxels(
        &mut self,
        renderer: &mut Renderer,
        volume: Option<Entity>,
        from: usize,
        area: Option<[f32; 4]>,
    ) -> Result<Entity, String> {
        let entity = self.bake_volume(volume).ok_or("Select an endless Voxel Volume to bake")?;
        renderer
            .bake_voxel_volume(&self.game.engine.world, entity, from, area)
            .map_err(|error| format!("Could not bake the Voxel Volume: {error:#}"))?;
        Ok(entity)
    }

    /// How far the bake under way, or the last, has got, as the calls give it,
    /// and whether the selected or first endless volume is baked from the
    /// edits it has now.
    pub(super) fn voxel_bake_json(&self, renderer: &Renderer) -> Json {
        let state = match self.bake_volume(None).and_then(|volume| renderer.voxel_volume_baked(volume)) {
            Some(true) => "baked",
            Some(false) => "out_of_date",
            None => "not_baked",
        };
        let mut json = self.voxel_bake_progress_json(renderer);
        json["state"] = json!(state);
        json
    }

    fn voxel_bake_progress_json(&self, renderer: &Renderer) -> Json {
        match renderer.voxel_bake() {
            Some(bake) => json!({
                "obj": crate::link::obj_ref(&self.game, bake.obj),
                "baking": !bake.finished,
                "first": bake.first,
                "ring": bake.ring,
                "rings": bake.rings,
                "area": bake.area,
                "done": bake.done,
                "total": bake.total,
                "unkept": bake.unkept,
                "stopped": bake.stopped,
                "error": bake.error,
                "kept_bytes": voxear_render::voxel_columns::columns_folder().map_or(0, |folder| folder_bytes(&folder)),
            }),
            None => json!({ "obj": null, "baking": false }),
        }
    }

    /// Starts or stops a bake from the Inspector's Bake button, and shows on
    /// it how far one under way has got.
    pub(super) fn update_voxel_bakes(&mut self, renderer: &mut Renderer) {
        // Edited since its bake, and left so for a few seconds: what the edits changed is baked again, in the
        // background; meanwhile the columns they reach are made from them, so they show at once.
        let out_of_date = self
            .bake_volume(None)
            .filter(|&volume| renderer.voxel_volume_baked(volume) == Some(false))
            .and_then(|volume| self.game.engine.world.get::<voxear_render::VoxelVolume>(volume))
            .map(|volume| std::sync::Arc::as_ptr(&volume.edits) as usize);
        self.bake_quiet = match (out_of_date, self.bake_quiet) {
            (Some(edits), Some((was, since))) if edits == was => {
                if since.elapsed() >= BAKE_QUIET && !self.is_playing() {
                    self.bake_after_save = true;
                }
                Some((was, since))
            }
            (Some(edits), _) => Some((edits, std::time::Instant::now())),
            (None, _) => None,
        };
        if std::mem::take(&mut self.bake_after_save) {
            match renderer.bake_voxel_volume_again(&self.game.engine.world) {
                Ok(true) => {
                    self.bake_quiet = None;
                    self.notify("Baking the Voxel Volume's changed columns");
                }
                Ok(false) => {}
                Err(error) => self.notify(&format!("Could not bake the Voxel Volume again: {error:#}")),
            }
        }
        let baking = renderer.voxel_bake().filter(|bake| !bake.finished);
        if self.inspector.bake_clicked(&self.ui) {
            match &baking {
                Some(_) => renderer.stop_voxel_bake(),
                None => {
                    if let Err(error) = self.bake_voxels(renderer, None, BAKE_FROM, None) {
                        self.notify(&error);
                    }
                }
            }
        }
        let text = match renderer.voxel_bake() {
            Some(bake) if !bake.finished => {
                format!("Baking {}%", (bake.done * 100).checked_div(bake.total).unwrap_or(0))
            }
            // Baked and up to date, or edited since and out of date: the bake shows the edits as they were.
            _ => match self.bake_volume(None).and_then(|volume| renderer.voxel_volume_baked(volume)) {
                Some(true) => "Baked".to_string(),
                Some(false) => "Bake (Out of Date)".to_string(),
                None => "Bake".to_string(),
            },
        };
        self.inspector.show_bake(&mut self.ui, &text);
    }
}

/// How many bytes the files under `folder` take.
fn folder_bytes(folder: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
            _ => entry.metadata().map_or(0, |metadata| metadata.len()),
        })
        .sum()
}
