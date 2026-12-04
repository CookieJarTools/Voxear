//! The project's build profiles for tools, through `vox editor call` and
//! `vox mcp`: each profile's settings with its base's folded in
//! (`build_profile.get`), and one setting changed as the Build window
//! changes it (`build_profile.set`), such as how a release build ships its
//! scripts. `vox build --profile` builds with one.

use serde_json::{Value as Json, json};
use voxear_engine::{build_profile, local_link::ErrorKind};

use super::{
    Editor,
    link_calls::{Called, done},
};
use crate::link::{bad, need_text, opt_text, refuse};

impl Editor {
    /// The project's profiles by name, the one built when none is named,
    /// and one profile's settings: the one asked for, or that one.
    pub(super) fn build_profile_get(&self, args: &Json) -> Called {
        let root = &self.game.project.root;
        let names = build_profile::profile_names(root);
        let default = build_profile::default_profile(root);
        let Some(name) = opt_text(args, "profile").map(str::to_string).or(default.clone()) else {
            return done(json!({ "profiles": names, "default": null }));
        };
        let profile = build_profile::load_profile(root, &name).map_err(|error| bad(format!("{error:#}")))?;
        let settings = serde_json::to_value(&profile).map_err(|error| refuse(ErrorKind::Failed, error.to_string()))?;
        done(json!({
            "profiles": names,
            "default": default,
            "profile": name,
            "base": build_profile::base_of(root, &name),
            "settings": settings,
        }))
    }

    /// Changes one setting of a profile, by its table and key, written only
    /// where it differs from the profile's base, as the Build window does.
    pub(super) fn build_profile_set(&mut self, args: &Json) -> Called {
        let root = self.game.project.root.clone();
        let name = need_text(args, "profile")?;
        let key = need_text(args, "key")?;
        let (table, key) = match key.split_once('.') {
            Some((table, key)) => (Some(table), key),
            None => (None, key),
        };
        let value = match args.get("value") {
            None | Some(Json::Null) => None,
            Some(value) => Some(toml::Value::try_from(value).map_err(|error| bad(format!("`value`: {error}")))?),
        };
        let path = build_profile::profile_path(&root, name);
        let before = std::fs::read_to_string(&path).map_err(|_| bad(format!("there is no build profile `{name}`")))?;
        build_profile::set_setting(&root, name, table, key, value).map_err(|error| bad(format!("{error:#}")))?;
        // A setting no profile has, or a value of the wrong kind, leaves the profile as it was.
        if let Err(error) = build_profile::load_profile(&root, name) {
            std::fs::write(&path, before).map_err(|error| refuse(ErrorKind::Failed, error.to_string()))?;
            return Err(bad(format!("{error:#}")));
        }
        self.build_profile_get(&json!({ "profile": name }))
    }
}
