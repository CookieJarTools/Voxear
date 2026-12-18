//! A Terrain from `vox editor call` and `vox mcp`: what its layers,
//! surfaces and grass are and how high its ground stands (`terrain.get`),
//! which of them the Inspector's rows reach (`terrain.pick`), layers and
//! surfaces added as the Inspector's lists add them, a picture or mesh
//! stamped as a dropped one is (`terrain.layer.add`, `terrain.surface.add`),
//! and the tool's brush painted at a place as a stroke in the Scene view
//! paints (`terrain.brush`). The rows of what is picked are set with
//! `field.set`, as every component's are.

use serde_json::{Value as Json, json};
use voxear_assets::AssetKind;
use voxear_engine::{
    local_link::{ErrorKind, LinkError},
    terrain::TerrainAsset,
};
use voxear_terrain::Terrain;

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::{
    history::ObjState,
    link::{self, bad, need, opt_bool, opt_pair, opt_text, refuse},
    terrain_props::{self, NEW_LAYERS, StampOf, TerrainTool},
};

/// The tools a Terrain shows, as `terrain.pick` names them.
pub const TERRAIN_TOOLS: &[&str] = &["layers", "sculpt", "paint", "grass", "settings"];

impl Editor {
    /// The Terrain on the call's `obj`, with its asset.
    fn terrain_arg(&self, args: &Json) -> Result<voxear_ecs::Entity, LinkError> {
        let entity = self.obj_arg(args)?;
        if self.game.engine.world.get::<TerrainAsset>(entity).is_none() {
            return Err(refuse(ErrorKind::NoSuchComponent, "the Obj has no Terrain on an asset"));
        }
        Ok(entity)
    }

    /// `terrain.get`: its layers, surfaces and grass, what is picked, and
    /// how high its ground stands against the ceiling.
    pub(super) fn terrain_get(&self, args: &Json) -> Called {
        let entity = self.terrain_arg(args)?;
        let world = &self.game.engine.world;
        let asset = world.get::<TerrainAsset>(entity).expect("checked");
        let path = |reference: &Option<String>| {
            let guid = reference.as_deref().and_then(|r| self.game.content.parse(r).ok()).and_then(|r| r.guid());
            guid.and_then(|guid| self.game.content.db().get(guid)).map(|entry| entry.path.clone())
        };
        let layers: Vec<Json> = (asset.file.layers.iter())
            .map(|layer| json!({ "name": layer.name, "kind": layer.kind.title(), "enabled": layer.enabled }))
            .collect();
        let surfaces: Vec<Json> = (asset.file.surfaces.iter())
            .map(|surface| json!({ "material": path(&surface.material), "cover": surface.cover.name() }))
            .collect();
        let grass: Vec<Json> =
            asset.file.grass.iter().map(|grass| json!({ "mesh": grass.mesh, "cover": grass.cover.name() })).collect();
        let ui = terrain_props::ui(world);
        let tool = TerrainTool::ALL.iter().position(|&t| t == ui.tool).unwrap_or_default();
        let range = world.get::<Terrain>(entity).map(|terrain| terrain.heights.range());
        let past = world.get::<Terrain>(entity).and_then(|terrain| terrain.heights.past_ceiling());
        done(json!({
            "layers": layers,
            "surfaces": surfaces,
            "grass": grass,
            "picked": { "tool": TERRAIN_TOOLS[tool], "layer": ui.layer, "surface": ui.surface, "grass": ui.grass },
            "lowest": range.map(|[low, _]| low),
            "highest": range.map(|[_, high]| high),
            "ceiling": voxear_terrain::heights::CEILING,
            "past_ceiling": past,
        }))
    }

    /// `terrain.pick`: the tool shown, and the layer, surface or kind of
    /// grass whose rows `field.set` reaches.
    pub(super) fn terrain_pick(&mut self, args: &Json) -> Called {
        let entity = self.terrain_arg(args)?;
        let world = &mut self.game.engine.world;
        let file = &world.get::<TerrainAsset>(entity).expect("checked").file;
        let (layers, surfaces, grass) = (file.layers.len(), file.surfaces.len(), file.grass.len());
        let index = |name: &str, count: usize| -> Result<Option<usize>, LinkError> {
            let Some(value) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
            let at = value.as_u64().ok_or_else(|| bad(format!("`{name}` is a whole number")))? as usize;
            if at >= count {
                return Err(bad(format!("`{name}` {at} is past the last of {count}")));
            }
            Ok(Some(at))
        };
        let (layer, surface, kind) = (index("layer", layers)?, index("surface", surfaces)?, index("grass", grass)?);
        if let Some(tool) = opt_text(args, "tool") {
            let at = TERRAIN_TOOLS.iter().position(|&t| t == tool).ok_or_else(|| bad(format!("no tool `{tool}`")))?;
            terrain_props::show_tool(world, TerrainTool::ALL[at]);
        }
        if let Some(at) = layer {
            terrain_props::pick_layer(world, at);
        }
        if let Some(at) = surface {
            terrain_props::pick_surface(world, at);
        }
        if let Some(at) = kind {
            terrain_props::pick_grass(world, at);
        }
        self.shown_again();
        self.terrain_get(args)
    }

    /// `terrain.layer.add`: a layer of a kind on top, or a Stamp layer of a
    /// picture or mesh, as one dropped on the list is; one step to undo.
    pub(super) fn terrain_layer_add(&mut self, args: &Json) -> Called {
        self.refuse_while_playing("add a terrain's layers")?;
        let entity = self.terrain_arg(args)?;
        let before = ObjState::of(&self.game.engine.world, entity)
            .ok_or_else(|| refuse(ErrorKind::NoSuchObj, "the Obj is gone"))?;
        let stamp = match (args.get("picture").filter(|v| !v.is_null()), args.get("mesh").filter(|v| !v.is_null())) {
            (Some(picture), _) => {
                let (_, path, kind) = link::resolve_project_asset(&self.game, picture)?;
                if kind != AssetKind::Texture {
                    return Err(bad(format!("{path} is not a picture")));
                }
                Some(StampOf::Picture(path))
            }
            (None, Some(mesh)) => Some(StampOf::Mesh(self.mesh_reference(mesh)?)),
            (None, None) => None,
        };
        let added = match stamp {
            Some(stamp) => terrain_props::add_stamp(&mut self.game, entity, stamp),
            None => {
                let kind = need(args, "kind")?.as_str().ok_or_else(|| bad("`kind` is text"))?;
                let choice = (NEW_LAYERS.iter().position(|name| name.eq_ignore_ascii_case(kind)))
                    .ok_or_else(|| bad(format!("no layer of kind `{kind}`; the kinds are {NEW_LAYERS:?}")))?;
                terrain_props::add_layer(&mut self.game, entity, choice)
            }
        };
        if !added {
            return Err(refuse(ErrorKind::Failed, "the layer was not added"));
        }
        self.record_change(entity, before);
        self.terrain_get(args)
    }

    /// `terrain.surface.add`: a surface of a material on top, as Add Surface
    /// or a material dropped on the list adds one; one step to undo.
    pub(super) fn terrain_surface_add(&mut self, args: &Json, renderer: &mut voxear_render::Renderer) -> Called {
        self.refuse_while_playing("add a terrain's surfaces")?;
        let entity = self.terrain_arg(args)?;
        let (_, path, kind) = link::resolve_project_asset(&self.game, need(args, "material")?)?;
        if kind != AssetKind::Material {
            return Err(bad(format!("{path} is not a material")));
        }
        let before = ObjState::of(&self.game.engine.world, entity)
            .ok_or_else(|| refuse(ErrorKind::NoSuchObj, "the Obj is gone"))?;
        let pick = crate::fields::Pick::Asset(Some(path));
        let field = terrain_props::TerrainField::NewSurface;
        if !terrain_props::pick(&mut self.game, Some(renderer), entity, field, &pick) {
            return Err(refuse(ErrorKind::Failed, "the surface was not added: a terrain holds 32 at most"));
        }
        self.record_change(entity, before);
        self.terrain_get(args)
    }

    /// `terrain.brush`: the Sculpt, Paint or Grass tool's brush, as the
    /// Inspector set it, held `seconds` at `at` (metres from the terrain's
    /// corner along x and z), inverted with `shift`; one step to undo.
    pub(super) fn terrain_brush(&mut self, args: &Json) -> Called {
        self.refuse_while_playing("paint a terrain")?;
        let entity = self.terrain_arg(args)?;
        let at = opt_pair(args, "at")?.ok_or_else(|| bad("`at` is missing"))?;
        let shift = opt_bool(args, "shift").unwrap_or(false);
        let seconds = args.get("seconds").and_then(Json::as_f64).unwrap_or(0.25).clamp(0.0, 60.0) as f32;
        if !terrain_props::ui(&self.game.engine.world).tool.brushes() {
            return Err(bad("show the Sculpt, Paint or Grass tool first (`terrain.pick` with `tool`)"));
        }
        let before = ObjState::of(&self.game.engine.world, entity)
            .ok_or_else(|| refuse(ErrorKind::NoSuchObj, "the Obj is gone"))?;
        let painted = self.terrain_tools.brush_at(&mut self.game, entity, at, shift, seconds);
        if !painted {
            return Err(refuse(
                ErrorKind::Failed,
                "the brush did not paint there: off the terrain, or nothing to paint",
            ));
        }
        let changed = self.record_change(entity, before);
        let height =
            self.game.engine.world.get::<Terrain>(entity).map(|terrain| terrain.heights.height_at(at[0], at[1]));
        done(json!({ "changed": changed, "height": height }))
    }

    /// A mesh as a call names it: a model's first mesh by the model, or one
    /// of its meshes as `<guid>#mesh0.0`, or a built-in one as `builtin:cube`.
    fn mesh_reference(&self, mesh: &Json) -> Result<String, LinkError> {
        if let Some(text) = mesh.as_str().filter(|text| text.contains('#') || text.starts_with("builtin:")) {
            return self.game.content.parse(text).map(|r| r.to_string()).map_err(|error| bad(format!("{error:#}")));
        }
        let (_, path, kind) = link::resolve_project_asset(&self.game, mesh)?;
        if kind != AssetKind::Model {
            return Err(bad(format!("{path} is not a model")));
        }
        Ok(path)
    }
}
