//! A level's settings and own scenes, as the Inspector shows them for a
//! `.level` selected in the Project, and the changes it makes to them: the
//! level it stands on, a scene added at the end, one put in another's place,
//! one taken out, another made the active one, one no longer required, one
//! loaded again on every level change, or what one counts for while the
//! level loads. Each change is written to the file at once, keeping its
//! comments and the rest as they were, as a material's fields are. A scene
//! added is written by its GUID, so renaming it keeps the level working, with
//! its path in a comment beside it, as the samples write them.

use anyhow::{Context, Result, ensure};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

/// One of a level's own scenes, as its file lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelEntry {
    /// The scene's GUID or path, as written.
    pub scene: String,
    /// Where new Objs go: the one marked so, or the first.
    pub active: bool,
    /// Off, the level passes over it if it fails to load.
    pub required: bool,
    /// On, it loads again when the level comes in, even if the level before
    /// had it loaded too.
    pub reload: bool,
    /// What it counts for while the level loads, against the others.
    pub weight: f32,
}

/// A change to a level's scenes, by their place in its file.
#[derive(Clone, Debug, PartialEq)]
pub enum LevelEdit {
    /// A scene added at the end: its GUID, and its path for the comment.
    Add {
        guid: String,
        path: String,
    },
    /// Another scene in this one's place, keeping its flags.
    Replace {
        at: usize,
        guid: String,
        path: String,
    },
    Remove(usize),
    /// The scene at `from` moved to `to`, the others making room, as a
    /// scene dragged in the Inspector's list is.
    Move {
        from: usize,
        to: usize,
    },
    /// This scene is the active one, and no other is marked so.
    Activate(usize),
    Require(usize, bool),
    Reload(usize, bool),
    Weight(usize, f32),
    /// The level this one stands on, by its GUID with its path for the
    /// comment, or none.
    StandsOn(Option<(String, String)>),
    /// The level's own ray-traced audio, over the project's: its `[audio]`,
    /// left out where it takes the project's in all.
    Audio(voxear_engine::sound_tracing::LevelAudio),
    /// How the level's still models are merged and drawn far off: its
    /// `[far_meshes]`, left out where it is all the defaults.
    FarMeshes(voxear_render::FarMeshSettings),
}

/// The level's far mesh settings, as its file writes them.
pub fn far_meshes(text: &str) -> Result<voxear_render::FarMeshSettings> {
    let file: toml::Table = toml::from_str(text).context("reading the level")?;
    match file.get("far_meshes") {
        Some(far) => far.clone().try_into().context("reading the level's [far_meshes]"),
        None => Ok(Default::default()),
    }
}

/// The level's own ray-traced audio, as its file writes it.
pub fn audio(text: &str) -> Result<voxear_engine::sound_tracing::LevelAudio> {
    let file: toml::Table = toml::from_str(text).context("reading the level")?;
    match file.get("audio") {
        Some(audio) => audio.clone().try_into().context("reading the level's [audio]"),
        None => Ok(Default::default()),
    }
}

/// The level a level's file says it stands on, as written: a GUID or a path.
pub fn stands_on(text: &str) -> Result<Option<String>> {
    let document: DocumentMut = text.parse().context("reading the level")?;
    Ok(document.get("stands_on").and_then(Item::as_str).map(str::to_string))
}

/// A level file's own scenes, in order, not those of the level it stands on.
/// The active one is the last marked so, as loading reads it, or the first.
pub fn entries(text: &str) -> Result<Vec<LevelEntry>> {
    let document: DocumentMut = text.parse().context("reading the level")?;
    let flag = |table: &Table, key: &str| table.get(key).and_then(Item::as_bool);
    let mut entries: Vec<LevelEntry> = scenes(&document)
        .map(|table| LevelEntry {
            scene: table.get("scene").and_then(Item::as_str).unwrap_or_default().to_string(),
            active: flag(table, "active").unwrap_or(false),
            required: flag(table, "required").unwrap_or(true),
            reload: flag(table, "reload").unwrap_or(false),
            weight: table.get("weight").and_then(|w| w.as_float().or(w.as_integer().map(|i| i as f64))).unwrap_or(1.0)
                as f32,
        })
        .collect();
    let active = entries.iter().rposition(|entry| entry.active).unwrap_or(0);
    for (at, entry) in entries.iter_mut().enumerate() {
        entry.active = at == active;
    }
    Ok(entries)
}

/// The level's text with `edit` made.
pub fn edit(text: &str, edit: &LevelEdit) -> Result<String> {
    let mut document: DocumentMut = text.parse().context("reading the level")?;
    let count = scenes(&document).count();
    if let LevelEdit::StandsOn(base) = edit {
        match base {
            Some((guid, path)) => {
                document["stands_on"] = value(guid);
                if let Some(written) = document["stands_on"].as_value_mut() {
                    written.decor_mut().set_suffix(format!("  # {path}"));
                }
            }
            None => drop(document.remove("stands_on")),
        }
        return Ok(document.to_string());
    }
    if let LevelEdit::Audio(audio) = edit {
        match audio.is_empty() {
            true => drop(document.remove("audio")),
            false => {
                let table = toml::Table::try_from(audio).context("writing the level's [audio]")?;
                let written: DocumentMut =
                    toml::to_string(&toml::Table::from_iter([("audio".to_string(), toml::Value::Table(table))]))?
                        .parse()?;
                document["audio"] = written["audio"].clone();
            }
        }
        return Ok(document.to_string());
    }
    if let LevelEdit::FarMeshes(far) = edit {
        match *far == voxear_render::FarMeshSettings::default() {
            true => drop(document.remove("far_meshes")),
            false => {
                let table = toml::Table::try_from(far).context("writing the level's [far_meshes]")?;
                let written: DocumentMut =
                    toml::to_string(&toml::Table::from_iter([("far_meshes".to_string(), toml::Value::Table(table))]))?
                        .parse()?;
                document["far_meshes"] = written["far_meshes"].clone();
            }
        }
        return Ok(document.to_string());
    }
    let index = match edit {
        LevelEdit::Add { .. } | LevelEdit::StandsOn(_) | LevelEdit::Audio(_) | LevelEdit::FarMeshes(_) => None,
        LevelEdit::Replace { at, .. }
        | LevelEdit::Remove(at)
        | LevelEdit::Move { from: at, .. }
        | LevelEdit::Activate(at)
        | LevelEdit::Require(at, _)
        | LevelEdit::Reload(at, _)
        | LevelEdit::Weight(at, _) => Some(*at),
    };
    ensure!(index.is_none_or(|at| at < count), "the level has no scene {}", index.unwrap_or_default() + 1);
    let list = document.entry("scene").or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
    let list = list.as_array_of_tables_mut().context("the level's `scene` is not a list of [[scene]] tables")?;
    match edit {
        LevelEdit::Add { guid, path } => {
            let mut table = Table::new();
            set_scene(&mut table, guid, path);
            // A line between scenes, as a person writes them.
            table.decor_mut().set_prefix("\n");
            list.push(table);
        }
        LevelEdit::Replace { at, guid, path } => {
            set_scene(list.get_mut(*at).context("the scene is listed")?, guid, path);
        }
        LevelEdit::Remove(at) => {
            list.remove(*at);
        }
        LevelEdit::Move { from, to } => {
            ensure!(*to < count, "the level has no scene {}", to + 1);
            let mut tables: Vec<Table> = list.iter().cloned().collect();
            // Tables are written where they were read, so each takes the place of the one now there.
            let places: Vec<Option<isize>> = tables.iter().map(Table::position).collect();
            let moved = tables.remove(*from);
            tables.insert(*to, moved);
            list.clear();
            for (mut table, place) in tables.into_iter().zip(places) {
                table.set_position(place);
                list.push(table);
            }
        }
        LevelEdit::Activate(at) => {
            for (place, table) in list.iter_mut().enumerate() {
                if place == *at {
                    table["active"] = value(true);
                } else {
                    table.remove("active");
                }
            }
        }
        LevelEdit::Require(at, required) => {
            let table = list.get_mut(*at).context("the scene is listed")?;
            if *required {
                table.remove("required");
            } else {
                table["required"] = value(false);
            }
        }
        LevelEdit::Reload(at, reload) => {
            let table = list.get_mut(*at).context("the scene is listed")?;
            if *reload {
                table["reload"] = value(true);
            } else {
                table.remove("reload");
            }
        }
        LevelEdit::Weight(at, weight) => {
            let table = list.get_mut(*at).context("the scene is listed")?;
            ensure!(weight.is_finite() && *weight >= 0.0, "a weight is 0 or more");
            // One is the default, so it is not written.
            match (*weight - 1.0).abs() < 1e-6 {
                true => drop(table.remove("weight")),
                false => table["weight"] = value(f64::from(*weight)),
            }
        }
        LevelEdit::StandsOn(_) | LevelEdit::Audio(_) | LevelEdit::FarMeshes(_) => {}
    }
    if list.is_empty() {
        document.remove("scene");
    }
    Ok(document.to_string())
}

/// Points a level's entry at a scene by its GUID, with its path in a
/// comment beside it.
fn set_scene(table: &mut Table, guid: &str, path: &str) {
    table["scene"] = value(guid);
    if let Some(scene) = table["scene"].as_value_mut() {
        scene.decor_mut().set_suffix(format!("  # {path}"));
    }
}

fn scenes(document: &DocumentMut) -> impl Iterator<Item = &Table> {
    document.get("scene").and_then(Item::as_array_of_tables).into_iter().flat_map(ArrayOfTables::iter)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "# Voxear level\nformat = 1\nstands_on = \"Levels/World.level\"\n\n[[scene]]\n\
                       scene = \"713a4d989c654c6ca23b1d63201e0090\"  # Scenes/Day.scene\n";

    #[test]
    fn scenes_are_added_marked_and_taken_out_keeping_the_comments() {
        let added = edit(DAY, &LevelEdit::Add { guid: "abc".into(), path: "Scenes/Lights.scene".into() }).unwrap();
        assert!(added.starts_with("# Voxear level\n"), "{added}");
        assert!(added.contains("scene = \"713a4d989c654c6ca23b1d63201e0090\"  # Scenes/Day.scene\n"), "{added}");
        assert!(added.ends_with("\n[[scene]]\nscene = \"abc\"  # Scenes/Lights.scene\n"), "{added}");
        let listed = entries(&added).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed[0].active && !listed[1].active, "the first is active until another is marked");

        let marked = edit(&added, &LevelEdit::Activate(1)).unwrap();
        let marked = edit(&marked, &LevelEdit::Require(0, false)).unwrap();
        let listed = entries(&marked).unwrap();
        assert!(!listed[0].active && listed[1].active);
        assert!(!listed[0].required && listed[1].required);
        assert!(marked.contains("required = false") && marked.contains("active = true"), "{marked}");
        let marked = edit(&marked, &LevelEdit::Require(0, true)).unwrap();
        assert!(!marked.contains("required"), "required is the default, so it is not written:\n{marked}");
        let reloaded = edit(&marked, &LevelEdit::Reload(1, true)).unwrap();
        assert!(entries(&reloaded).unwrap()[1].reload && reloaded.contains("reload = true"), "{reloaded}");
        assert_eq!(edit(&reloaded, &LevelEdit::Reload(1, false)).unwrap(), marked, "off is the default, not written");

        let replaced =
            edit(&marked, &LevelEdit::Replace { at: 1, guid: "def".into(), path: "Scenes/Dusk.scene".into() });
        let replaced = replaced.unwrap();
        assert!(replaced.contains("scene = \"def\"  # Scenes/Dusk.scene\nactive = true"), "{replaced}");
        assert!(!replaced.contains("abc"), "{replaced}");

        let weighed = edit(&marked, &LevelEdit::Weight(1, 3.0)).unwrap();
        assert!(weighed.contains("weight = 3.0") && entries(&weighed).unwrap()[1].weight == 3.0, "{weighed}");
        assert_eq!(edit(&weighed, &LevelEdit::Weight(1, 1.0)).unwrap(), marked, "one is the default, not written");

        let moved = edit(&marked, &LevelEdit::Move { from: 1, to: 0 }).unwrap();
        let order = entries(&moved).unwrap();
        assert_eq!((&order[0].scene, &order[1].scene), (&listed[1].scene, &listed[0].scene), "{moved}");
        assert!(
            order[0].active && moved.contains("scene = \"abc\"  # Scenes/Lights.scene"),
            "its flags and comment go too"
        );
        assert_eq!(edit(&moved, &LevelEdit::Move { from: 0, to: 1 }).unwrap(), marked, "and back as it was");
        assert!(edit(&marked, &LevelEdit::Move { from: 0, to: 2 }).is_err(), "no third place");

        let taken = edit(&marked, &LevelEdit::Remove(1)).unwrap();
        assert_eq!(
            entries(&taken).unwrap(),
            [LevelEntry { scene: listed[0].scene.clone(), active: true, required: true, reload: false, weight: 1.0 }]
        );
        let empty = edit(&taken, &LevelEdit::Remove(0)).unwrap();
        assert!(!empty.contains("[[scene]]") && empty.contains("stands_on"), "{empty}");
        assert!(edit(&empty, &LevelEdit::Remove(0)).is_err(), "no scene to take out");
        let again = edit(&empty, &LevelEdit::Add { guid: "abc".into(), path: "Scenes/Lights.scene".into() }).unwrap();
        assert_eq!(entries(&again).unwrap().len(), 1, "a level made empty takes scenes again:\n{again}");
    }

    #[test]
    fn the_level_it_stands_on_is_set_by_guid_and_taken_away() {
        let set = edit(DAY, &LevelEdit::StandsOn(Some(("abc".into(), "Levels/Core.level".into())))).unwrap();
        assert!(set.contains("stands_on = \"abc\"  # Levels/Core.level\n"), "{set}");
        assert_eq!(stands_on(&set).unwrap().as_deref(), Some("abc"));
        assert!(set.contains("scene = \"713a4d989c654c6ca23b1d63201e0090\""), "the scenes stay: {set}");
        let gone = edit(&set, &LevelEdit::StandsOn(None)).unwrap();
        assert!(!gone.contains("stands_on") && stands_on(&gone).unwrap().is_none(), "{gone}");
    }

    #[test]
    fn a_new_level_takes_its_first_scene() {
        let new = "# Voxear level: list its scenes as [[scene]] tables.\nformat = 1\n";
        let text = edit(new, &LevelEdit::Add { guid: "abc".into(), path: "Scenes/Castle.scene".into() }).unwrap();
        let file: voxear_engine::LevelFile = toml::from_str(&text).unwrap();
        assert_eq!(file.scenes.len(), 1, "{text}");
        assert_eq!(file.scenes[0].scene, "abc");
    }

    #[test]
    fn a_levels_far_mesh_settings_are_written_into_its_file_and_taken_out_at_their_defaults() {
        use voxear_render::FarMeshSettings;
        let own = FarMeshSettings { distance: 450.0, triangles: 8000, ..FarMeshSettings::default() };
        let written = edit(DAY, &LevelEdit::FarMeshes(own)).unwrap();
        assert!(written.contains("[far_meshes]") && written.contains("distance = 450"), "{written}");
        assert_eq!(far_meshes(&written).unwrap(), own, "read back");
        let file: voxear_engine::LevelFile = toml::from_str(&written).unwrap();
        assert_eq!(file.far_meshes, Some(own), "as the engine reads it");
        let plain = edit(&written, &LevelEdit::FarMeshes(FarMeshSettings::default())).unwrap();
        assert!(!plain.contains("far_meshes"), "{plain}");
    }

    #[test]
    fn a_levels_own_audio_is_written_into_its_file_and_taken_out_when_it_is_the_projects() {
        use voxear_engine::sound_tracing::{LevelAudio, RayQualityName};
        let own = LevelAudio { ray_traced: Some(true), ray_quality: Some(RayQualityName::High), ray_budget: None };
        let written = edit(DAY, &LevelEdit::Audio(own)).unwrap();
        assert!(written.starts_with("# Voxear level\n") && written.contains("[audio]"), "{written}");
        assert_eq!(audio(&written).unwrap(), own, "read back");
        assert_eq!(entries(&written).unwrap().len(), 1, "its scenes as they were");
        let projects = edit(&written, &LevelEdit::Audio(LevelAudio::default())).unwrap();
        assert!(!projects.contains("audio"), "{projects}");
    }
}
