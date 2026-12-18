//! Baking the open level's far meshes, from the palette's Bake Far Meshes, a
//! level's Inspector or `far_meshes.bake`: its still models' meshes are read
//! back from the GPU and merged, cell by cell, into one simplified mesh for
//! each material (see `voxear_engine::far_meshes`), written beside the level
//! as its `.farmeshes` file and put on the level at once, so it draws them
//! from the next frame, as the game does when the level opens.

use voxear_engine::far_meshes;
use voxear_render::Renderer;

use super::Editor;

/// What a bake made: its cells and triangles, what it took in, the file it
/// wrote with its size, and how long it took.
#[derive(Clone, Debug)]
pub(crate) struct FarMeshesBaked {
    pub cells: usize,
    pub objs: usize,
    pub triangles: usize,
    pub source_triangles: usize,
    pub file: String,
    pub bytes: u64,
    pub seconds: f32,
}

impl Editor {
    /// Bakes the open level's far meshes, all at once.
    pub(crate) fn bake_far_meshes(&mut self, renderer: &mut Renderer) -> Result<FarMeshesBaked, String> {
        let baked = self.try_bake_far_meshes(renderer);
        match &baked {
            Ok(baked) => self.notify(&format!(
                "Baked {} far mesh cells from {} Objs: {} triangles, from {}",
                baked.cells, baked.objs, baked.triangles, baked.source_triangles
            )),
            Err(error) => self.notify(&format!("Could not bake the far meshes: {error}")),
        }
        baked
    }

    fn try_bake_far_meshes(&mut self, renderer: &mut Renderer) -> Result<FarMeshesBaked, String> {
        if self.is_playing() {
            return Err("stop playing to bake the level's far meshes".into());
        }
        let Some(level) = self.game.levels.current().map(str::to_string) else {
            return Err("open a level to bake its far meshes".into());
        };
        let settings = far_meshes::level_settings(&mut self.game.content, &level);
        let world = &self.game.engine.world;
        let made = far_meshes::bake(&self.game.levels, world, renderer, &settings);
        let bytes = far_meshes::write(&made.baked);
        let file = far_meshes::far_meshes_file(&level);
        if let Err(error) = std::fs::write(self.game.project.root.join(&file), &bytes) {
            return Err(format!("could not write {file}: {error}"));
        }
        let cells = far_meshes::put_on(&self.game.levels, &mut self.game.engine.world, &made.baked, settings);
        if let Err(error) = self.game.content.rescan() {
            tracing::warn!("could not look through the project again: {error:#}");
        }
        self.game.content.forget(&file);
        self.project.refresh(&mut self.ui, self.game.content.db(), Some(&file));
        self.refresh_other_projects();
        let shown = self.inspector.shown_asset().filter(|item| item.path == level).cloned();
        if let Some(item) = shown {
            self.inspector.show_asset(&mut self.ui, &self.game, &item);
        }
        let baked = FarMeshesBaked {
            cells,
            objs: made.objs,
            triangles: made.baked.triangles(),
            source_triangles: made.source_triangles,
            file,
            bytes: bytes.len() as u64,
            seconds: made.seconds,
        };
        tracing::info!(
            "baked {level}'s far meshes: {} cells, {} Objs, {} triangles from {}, {} bytes, in {:.2} s",
            baked.cells,
            baked.objs,
            baked.triangles,
            baked.source_triangles,
            baked.bytes,
            baked.seconds
        );
        Ok(baked)
    }

    /// Bakes the far meshes of the level at `path`, if it is the open one.
    pub(super) fn bake_level_far_meshes(&mut self, path: &str, renderer: &mut Renderer) {
        if self.game.levels.current() == Some(path) {
            let _ = self.bake_far_meshes(renderer);
            return;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        self.notify(&format!("Open {} to bake its far meshes", name.trim_end_matches(".level")));
    }
}
