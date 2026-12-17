//! Six-way flipbooks baked in the editor, for `vox editor call` and
//! `vox mcp`: `particles.bake_flipbook` simulates an explosion, a puff of
//! smoke or a fire, writes its two pictures into the project, and may give
//! them to a Particle System to draw with.

use serde_json::{Value as Json, json};
use voxear_engine::local_link::ErrorKind;
use voxear_render::{
    ParticleSystem, ParticleTexture, Renderer,
    six_way::{SixWayBake, SixWayKind},
};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    history::ObjState,
    link::{self, bad, opt_text, refuse},
    project_view::ProjectEvent,
};

/// The second picture's path beside the first's: `Effects/Blast.png` has
/// `Effects/Blast Light Map.png`.
pub(crate) fn light_map_path(path: &str) -> String {
    let stem = path.strip_suffix(".png").unwrap_or(path);
    format!("{stem} Light Map.png")
}

impl Editor {
    pub(super) fn particles_bake_flipbook(&mut self, args: &Json, renderer: &mut Renderer) -> Called {
        let kind = match opt_text(args, "kind") {
            None => SixWayKind::Explosion,
            Some(name) => SixWayKind::ALL
                .into_iter()
                .find(|kind| kind.name().eq_ignore_ascii_case(name))
                .ok_or_else(|| bad(format!("`{name}` is not explosion, smoke or fire")))?,
        };
        let mut bake = SixWayBake::of(kind);
        if let Some(tiles) = link::opt_wholes(args, "tiles")? {
            let [across, down] = tiles[..] else { return Err(bad("`tiles` is [across, down]")) };
            bake.tiles = [across, down].map(|n| n.clamp(1, 16));
        }
        let whole = |name: &str| args.get(name).and_then(Json::as_u64).map(|n| n as u32);
        let number = |name: &str| args.get(name).and_then(Json::as_f64).map(|n| n as f32);
        bake.frame_size = whole("frame_size").map_or(bake.frame_size, |n| n.clamp(16, 512));
        bake.grid = whole("grid").map_or(bake.grid.min(bake.frame_size), |n| n.clamp(16, 256));
        bake.seed = whole("seed").unwrap_or(bake.seed);
        bake.billows = whole("billows").unwrap_or(bake.billows);
        bake.density = number("density").map_or(bake.density, |n| n.max(0.0));
        bake.detail = number("detail").map_or(bake.detail, |n| n.max(0.0));
        bake.heat = number("heat").map_or(bake.heat, |n| n.max(0.0));
        let path = match opt_text(args, "path") {
            Some(path) if path.ends_with(".png") => path.to_string(),
            Some(_) => return Err(bad("`path` is a project path ending .png")),
            None => format!("Effects/{} Flipbook.png", kind.name()),
        };
        let second = light_map_path(&path);
        // The Particle System it is for, found before anything is written.
        let target = match args.get("obj").filter(|obj| !obj.is_null()) {
            Some(obj) => {
                let entity = link::resolve_obj(&self.game, obj)?;
                if !self.game.engine.world.has::<ParticleSystem>(entity) {
                    return Err(refuse(ErrorKind::NoSuchComponent, "the Obj has no Particle System"));
                }
                Some(entity)
            }
            None => None,
        };
        let root = self.game.project.root.clone();
        if let Some(folder) = root.join(&path).parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| refuse(ErrorKind::Failed, format!("making {}: {error}", folder.display())))?;
        }
        let began = std::time::Instant::now();
        let book = bake.bake();
        let seconds = began.elapsed().as_secs_f32();
        book.save(&root.join(&path), &root.join(&second))
            .map_err(|error| refuse(ErrorKind::Failed, format!("{error:#}")))?;
        self.files_seen();
        self.project_event(ProjectEvent::Changed { select: Some(path.clone()), rename: false }, renderer);

        // Given to a Particle System: drawn with it, played through over each particle's life, lit and glowing.
        let mut given = None;
        if let Some(entity) = target {
            let db = self.game.content.db();
            let guid = |path: &str| {
                db.guid_of(path)
                    .ok_or_else(|| refuse(ErrorKind::Failed, format!("{path} is not in the project's assets yet")))
            };
            let (texture, light_map) = (guid(&path)?, guid(&second)?);
            let world = &mut self.game.engine.world;
            let before = ObjState::of(world, entity).ok_or_else(|| refuse(ErrorKind::NoSuchObj, "the Obj is gone"))?;
            let system = world
                .get_mut::<ParticleSystem>(entity)
                .ok_or_else(|| refuse(ErrorKind::NoSuchComponent, "the Obj has no Particle System"))?;
            system.texture = ParticleTexture::Asset(texture);
            system.light_map = ParticleTexture::Asset(light_map);
            system.tiles = book.tiles;
            system.animate = true;
            system.lit = true;
            system.six_way = true;
            if bake.heat > 0.0 && system.emission == 0.0 {
                system.emission = 3.0;
            }
            given = Some(self.record_change(entity, before));
        }
        done(json!({
            "texture": link::asset_ref(&self.game, &path),
            "light_map": link::asset_ref(&self.game, &second),
            "tiles": book.tiles,
            "size": [book.width, book.height],
            "seconds": seconds,
            "given": given,
        }))
    }
}
