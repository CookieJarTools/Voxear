//! Leaving behind what a packaged app that started Voxear set for itself.
//!
//! An app packaged as a single file with its own libraries mounts itself
//! under `$APPDIR` and points `LD_LIBRARY_PATH`, the GTK settings and more
//! into that mount. Voxear started from such an app inherits all of it, and
//! so does every program Voxear starts: .NET then loads the app's own older
//! `libcrypto.so.3` and the scripts fail to build. The loader reads
//! `LD_LIBRARY_PATH` only as a program starts, so a program that finds
//! itself started this way starts itself again without it.

use std::ffi::OsString;
use std::path::Path;

/// The variables a packaged app sets that are left out when one of them
/// reaches into the app's mount, though their values don't start there.
const SET_BY_THE_APP: [&str; 3] = ["APPDIR", "APPIMAGE", "ARGV0"];

/// What the environment should be without the packaged app mounted at
/// `appdir`: the variables to remove, and the lists of paths to set with the
/// app's own paths left out. `None` when nothing reaches into it.
pub fn cleaned(vars: impl IntoIterator<Item = (OsString, OsString)>, appdir: &Path) -> Option<Cleaned> {
    let inside = |value: &str| !appdir.as_os_str().is_empty() && Path::new(value).starts_with(appdir);
    let mut cleaned = Cleaned::default();
    for (name, value) in vars {
        let (Some(name), Some(value)) = (name.to_str(), value.to_str()) else { continue };
        if SET_BY_THE_APP.contains(&name) {
            cleaned.remove.push(name.to_string());
            continue;
        }
        if !value.split(':').any(inside) {
            continue;
        }
        let kept: Vec<&str> = value.split(':').filter(|part| !part.is_empty() && !inside(part)).collect();
        match kept.is_empty() {
            true => cleaned.remove.push(name.to_string()),
            false => cleaned.set.push((name.to_string(), kept.join(":"))),
        }
    }
    let reaches_in =
        cleaned.remove.iter().any(|name| !SET_BY_THE_APP.contains(&name.as_str())) || !cleaned.set.is_empty();
    reaches_in.then_some(cleaned)
}

/// The environment with a packaged app's own paths left out.
#[derive(Debug, Default, PartialEq)]
pub struct Cleaned {
    pub remove: Vec<String>,
    pub set: Vec<(String, String)>,
}

/// Starts this program again without the environment of the packaged app
/// that started it, if one did and this program isn't that app itself.
/// Returns when there is nothing to leave or starting again fails.
pub fn leave_packaged_app() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let Some(appdir) = std::env::var_os("APPDIR") else { return };
        let appdir = Path::new(&appdir);
        let Ok(exe) = std::env::current_exe() else { return };
        if exe.starts_with(appdir) {
            return;
        }
        let Some(cleaned) = cleaned(std::env::vars_os(), appdir) else { return };
        let mut command = std::process::Command::new(&exe);
        command.args(std::env::args_os().skip(1));
        for name in &cleaned.remove {
            command.env_remove(name);
        }
        for (name, value) in &cleaned.set {
            command.env(name, value);
        }
        // Only returns if the program couldn't be started again.
        let error = command.exec();
        eprintln!("could not leave the environment of the app that started Voxear: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs.iter().map(|(n, v)| (OsString::from(n), OsString::from(v))).collect()
    }

    #[test]
    fn the_apps_own_paths_are_left_out_and_the_rest_kept() {
        let appdir = Path::new("/tmp/.mount_appXYZ");
        let cleaned = cleaned(
            vars(&[
                ("APPDIR", "/tmp/.mount_appXYZ"),
                ("APPIMAGE", "/home/me/.local/bin/app"),
                ("LD_LIBRARY_PATH", "/tmp/.mount_appXYZ/usr/lib/:/tmp/.mount_appXYZ/lib64/:"),
                ("XDG_DATA_DIRS", "/tmp/.mount_appXYZ/usr/share:/usr/share:/usr/local/share"),
                ("GTK_PATH", "/tmp/.mount_appXYZ//usr/lib/gtk-3.0"),
                ("HOME", "/home/me"),
                ("PATH", "/usr/bin:/bin"),
            ]),
            appdir,
        )
        .unwrap();
        assert_eq!(cleaned.remove, ["APPDIR", "APPIMAGE", "LD_LIBRARY_PATH", "GTK_PATH"]);
        assert_eq!(cleaned.set, [("XDG_DATA_DIRS".to_string(), "/usr/share:/usr/local/share".to_string())]);
    }

    #[test]
    fn nothing_to_leave_where_nothing_reaches_into_the_app() {
        let appdir = Path::new("/tmp/.mount_appXYZ");
        assert_eq!(cleaned(vars(&[("APPDIR", "/tmp/.mount_appXYZ"), ("PATH", "/usr/bin")]), appdir), None);
        assert_eq!(cleaned(vars(&[("LD_LIBRARY_PATH", "/opt/lib")]), Path::new("")), None);
    }
}
