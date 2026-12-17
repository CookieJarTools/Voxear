//! Models read from their own files, kept cooked in the project's `.voxear/ImportCache`: one made again from the same
//! files is read back rather than made, as a box model's meshes and meshlets, which take tens of milliseconds, or an
//! FBX file's clips, which take more. A model's key covers its file, its `.meta`, the files it reads beside it with
//! theirs, the cooked format's version and the engine's own program, so changing any of them, or the engine, makes it
//! again. What is made is cooked and
//! written on a thread of its own; what goes unused for a month is deleted.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime},
};

use anyhow::Result;
use voxear_render::{COOKED_VERSION, CookedModel, PreparedModel};

/// How long a cooked model is kept unused.
const KEPT_UNUSED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What a model is kept as: whole, to draw, or its skeleton and clips alone, for a file read only for its clips.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    Whole,
    Clips,
}

/// A project's cooked models, or none for content that is not read from a project's folder.
#[derive(Clone, Default)]
pub(crate) struct ImportCache {
    folder: Option<PathBuf>,
}

impl ImportCache {
    /// The cache of the project at `root`, whose models unused for a month are deleted behind the game.
    pub fn open(root: &Path) -> Self {
        let folder = root.join(".voxear").join("ImportCache");
        let old = folder.clone();
        let _ = std::thread::Builder::new().name("Import Cache".into()).spawn(move || forget_unused(&old));
        Self { folder: Some(folder) }
    }

    /// The key of the model at `path`, from every file it reads with `read`; none where there is no cache.
    pub fn key(&self, path: &str, kept: Kept, read: &mut dyn FnMut(&str) -> Result<Vec<u8>>) -> Option<String> {
        self.folder.as_ref()?;
        let bytes = read(path).ok()?;
        let mut files = vec![format!("{path}.meta")];
        for file in voxear_render::companion_files(path, &bytes).unwrap_or_default() {
            files.push(format!("{file}.meta"));
            files.push(file);
        }
        // Two hashes of 64 bits each, the second seeded apart.
        let mut hashers = [DefaultHasher::new(), DefaultHasher::new()];
        hashers[1].write_u8(1);
        for hasher in &mut hashers {
            (COOKED_VERSION, engine(), kept == Kept::Clips, path, &bytes).hash(hasher);
        }
        for file in files {
            let bytes = read(&file).unwrap_or_default();
            hashers.iter_mut().for_each(|hasher| (&file, &bytes).hash(hasher));
        }
        Some(format!("{:016x}{:016x}", hashers[0].finish(), hashers[1].finish()))
    }

    /// The model kept under `key`, if it is.
    pub fn get(&self, key: &str, path: &str) -> Option<CookedModel> {
        let file = self.folder.as_ref()?.join(format!("{key}.model"));
        let bytes = std::fs::read(&file).ok()?;
        match CookedModel::from_bytes(path, &bytes) {
            Ok(model) => {
                // Used now: it is kept a month from today.
                let opened = std::fs::File::options().write(true).open(&file);
                let _ = opened.and_then(|opened| opened.set_modified(SystemTime::now()));
                Some(model)
            }
            Err(error) => {
                tracing::debug!("the cooked {path} in the import cache could not be read: {error:#}");
                None
            }
        }
    }

    /// Cooks `model` and keeps it under `key`, on a thread of its own.
    pub fn keep(&self, key: Option<String>, kept: Kept, model: PreparedModel) {
        let (Some(folder), Some(key)) = (self.folder.clone(), key) else { return };
        let write = move || {
            let model = match kept {
                Kept::Whole => model,
                Kept::Clips => model.animation_only(),
            };
            let written = model.cook().and_then(|cooked| write(&folder, &key, &cooked.to_bytes()));
            if let Err(error) = written {
                tracing::debug!("{} was not kept in the import cache: {error:#}", model.path());
            }
        };
        let _ = std::thread::Builder::new().name("Import Cache".into()).spawn(write);
    }
}

/// The engine's program as it is built, its size and when it was written: another build may make models otherwise.
fn engine() -> (u64, u128) {
    static ENGINE: OnceLock<(u64, u128)> = OnceLock::new();
    *ENGINE.get_or_init(|| {
        let meta = std::env::current_exe().and_then(std::fs::metadata);
        let written = meta.as_ref().ok().and_then(|meta| meta.modified().ok());
        let since = written.and_then(|written| written.duration_since(SystemTime::UNIX_EPOCH).ok());
        (meta.map_or(0, |meta| meta.len()), since.unwrap_or_default().as_nanos())
    })
}

/// Writes a cooked model under another name first, so another game or editor never reads half of it.
fn write(folder: &Path, key: &str, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let unique = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let part = folder.join(format!("{key}.{}-{unique}.part", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, folder.join(format!("{key}.model")))?;
    Ok(())
}

/// Deletes the models not used for a month, and parts a game that stopped left.
fn forget_unused(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let changed = entry.metadata().and_then(|meta| meta.modified()).ok();
        let age = changed.and_then(|changed| now.duration_since(changed).ok()).unwrap_or_default();
        let part = entry.path().extension().is_some_and(|extension| extension == "part");
        if age > KEPT_UNUSED || (part && age > Duration::from_secs(60 * 60)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_file() -> &'static str {
        "version = 1\n"
    }

    #[test]
    fn a_key_changes_with_the_file_and_its_settings_and_not_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ImportCache { folder: Some(dir.path().join("cache")) };
        let mut files = std::collections::HashMap::from([("a.boxmodel".to_string(), box_file().as_bytes().to_vec())]);
        let mut key = |files: &std::collections::HashMap<String, Vec<u8>>, kept| {
            let mut read = |file: &str| files.get(file).cloned().ok_or_else(|| anyhow::anyhow!("no {file}"));
            cache.key("a.boxmodel", kept, &mut read).unwrap()
        };
        let first = key(&files, Kept::Whole);
        assert_eq!(key(&files, Kept::Whole), first, "the same files, the same key");
        assert_ne!(key(&files, Kept::Clips), first, "kept for its clips alone, apart");
        files.insert("a.boxmodel.meta".to_string(), b"[import]\nscale = 2.0\n".to_vec());
        let set = key(&files, Kept::Whole);
        assert_ne!(set, first, "its settings changed");
        files.insert("a.boxmodel".to_string(), b"version = 2\n".to_vec());
        assert_ne!(key(&files, Kept::Whole), set, "its file changed");
        assert!(ImportCache::default().key("a.boxmodel", Kept::Whole, &mut |_| Ok(Vec::new())).is_none());
    }

    #[test]
    fn models_unused_for_a_month_and_parts_left_go() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("cache");
        let cache = ImportCache { folder: Some(folder.clone()) };
        assert!(cache.get("missing", "a.glb").is_none());
        write(&folder, "unused", b"old").unwrap();
        std::fs::write(folder.join("left.1-2.part"), b"half").unwrap();
        let month_ago = SystemTime::now() - KEPT_UNUSED - Duration::from_secs(60);
        for name in ["unused.model", "left.1-2.part"] {
            std::fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(month_ago).unwrap();
        }
        write(&folder, "used", b"new").unwrap();
        forget_unused(&folder);
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["used.model"]);
    }
}
