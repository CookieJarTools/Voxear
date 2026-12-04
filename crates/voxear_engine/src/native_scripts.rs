//! A release build's scripts compiled ahead of time to native code.
//!
//! The game's scripts, their packages', `Voxear.Core` and the engine's
//! modules they use are compiled by .NET's native compiler into one library,
//! `NativeScripts.so` on Linux and `NativeScripts.dll` on Windows, which the
//! player loads in place of starting .NET. It holds machine code and no IL,
//! so a .NET decompiler has nothing to open, and the player needs no .NET
//! install. The editor, `vox run` and development builds keep assemblies, for
//! hot reload and debugging.
//!
//! The compiler is a NuGet package, fetched on the first native build as
//! any package is, and it links with the platform's C toolchain: clang or gcc
//! on Linux, Visual Studio's C++ tools on Windows. A build compiles for the
//! machine it runs on; compiling for another platform is not possible.
//!
//! The game's assemblies, `Voxear.Core` and the modules are kept whole, as
//! the engine finds behaviours, fields and components by name at run time;
//! libraries from NuGet keep only what is used. Code made at run time has no place in a
//! native build: a scene's components are reached through methods
//! `Voxear.Analyzers` makes as the scripts compile, and hot reload is left
//! out.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use voxear_scripting::PACKAGE_ASSEMBLIES;

use crate::{
    project::{Project, core_assembly},
    scripts,
};

/// The library's name, without its platform's extension.
pub const LIBRARY: &str = "NativeScripts";

/// The list of assemblies the compiler keeps whole, beside the project.
const KEPT_FILE: &str = "Kept.xml";

/// How long the native compile may take: the first fetches the compiler.
const COMPILE_LIMIT: Duration = Duration::from_secs(20 * 60);

/// The library's file name on `platform`.
pub fn library_file(platform: &str) -> String {
    if platform.starts_with("windows") { format!("{LIBRARY}.dll") } else { format!("{LIBRARY}.so") }
}

/// What this machine lacks to compile scripts to native code for
/// `platform`, or `None` when it has it all.
pub fn missing_toolchain(platform: &str) -> Option<String> {
    let host = crate::build_profile::host_platform();
    if platform != host {
        return Some(format!("native code for {platform} is compiled on {platform}, and this machine is {host}"));
    }
    if cfg!(windows) {
        return (!has_visual_cpp()).then(|| {
            "compiling scripts to native code needs Visual Studio's C++ tools (the \"Desktop development with C++\" workload)"
                .to_string()
        });
    }
    let found = ["clang", "gcc"].into_iter().any(|program| on_path(program).is_some());
    (!found).then(|| "compiling scripts to native code needs clang or gcc, which are not installed".to_string())
}

/// Compiles the scripts built at `assembly`, in Release, with their
/// packages, `Voxear.Core` and the project's modules, into one library for
/// `platform`, in a folder of the project's own. Returns the library.
pub fn compile(project: &Project, assembly: &Path, platform: &str) -> Result<PathBuf> {
    let folder = project.root.join(".voxear").join("Scripts").join("Native");
    std::fs::create_dir_all(&folder).with_context(|| format!("making {}", folder.display()))?;
    let csproj = folder.join(format!("{LIBRARY}.csproj"));
    let (text, kept) = host_project(project, assembly)?;
    std::fs::write(&csproj, text).with_context(|| format!("writing {}", csproj.display()))?;
    let descriptor = folder.join(KEPT_FILE);
    std::fs::write(&descriptor, kept).with_context(|| format!("writing {}", descriptor.display()))?;

    let out = folder.join("out");
    if out.exists() {
        std::fs::remove_dir_all(&out).with_context(|| format!("clearing {}", out.display()))?;
    }
    let mut command = Command::new(scripts::dotnet_exe()?);
    command
        .args(["publish", "-c", "Release", "--nologo", "-v", "quiet", "-clp:ErrorsOnly;NoSummary"])
        .args(["-r", rid(platform)])
        .arg("-o")
        .arg(&out)
        // The project may sit in a folder whose own build settings are not this library's.
        .args(["-p:ImportDirectoryBuildProps=false", "-p:ImportDirectoryBuildTargets=false"])
        .arg(&csproj)
        .env("DOTNET_NOLOGO", "1");
    tracing::info!("compiling the scripts to native code");
    let output = scripts::output_within(&mut command, COMPILE_LIMIT).context("compiling the scripts to native code")?;
    if !output.status.success() {
        let printed = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
        for line in printed.lines().map(str::trim).filter(|line| !line.is_empty()) {
            tracing::error!(target: "compiler", "{line}");
        }
    }
    ensure!(output.status.success(), "compiling the scripts to native code failed");
    let library = out.join(library_file(platform));
    ensure!(library.is_file(), "the native compiler made no {}", library.display());
    Ok(library)
}

/// The C# project that compiles everything into the library, and the list
/// of the assemblies it keeps whole. It has no code of its own: the game's
/// assemblies are its references, and `Voxear.Core` gives the library its
/// one entry point. Kept whole means every type with all its members and
/// interfaces, as code that finds them by name may need: an asset field is
/// known by its type's `IAsset` interface, which nothing else uses.
fn host_project(project: &Project, assembly: &Path) -> Result<(String, String)> {
    let core = core_assembly("Release");
    ensure!(core.is_file(), "{} is missing; build managed/Voxear.slnx in Release first", core.display());
    let built = assembly.parent().context("the scripts were built nowhere")?;

    // Kept whole, as they are reached by name.
    let mut kept = vec![core.clone()];
    kept.extend(
        project
            .modules()
            .on()
            .filter_map(|module| module.assembly())
            .map(|name| core.with_file_name(format!("{name}.dll"))),
    );
    kept.extend(voxear_scripting::package_assemblies(assembly));
    kept.push(assembly.to_path_buf());
    // Libraries the scripts use, from NuGet, which keep only what is used.
    let mut libraries = Vec::new();
    for entry in std::fs::read_dir(built).with_context(|| format!("reading {}", built.display()))? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let ours = kept.iter().any(|kept| kept.file_name() == path.file_name()) || name.starts_with("Voxear.");
        if name.ends_with(".dll") && !ours && holds_il(&path)? {
            libraries.push(path);
        }
    }

    let reference = |path: &PathBuf| format!("\t\t<Reference Include=\"{}\" />\n", xml(&path.display().to_string()));
    let whole = |path: &PathBuf| {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("\t<assembly fullname=\"{}\" preserve=\"all\" />\n", xml(&name))
    };
    let references: String = kept.iter().chain(&libraries).map(reference).collect();
    let descriptor = format!("<linker>\n{}</linker>\n", kept.iter().map(whole).collect::<String>());
    let project = format!(
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n\
         \t<!-- Written by Voxear for each release build: the game's scripts compiled to native code. -->\n\
         \t<PropertyGroup>\n\
         \t\t<TargetFramework>net10.0</TargetFramework>\n\
         \t\t<OutputType>Library</OutputType>\n\
         \t\t<AssemblyName>{LIBRARY}</AssemblyName>\n\
         \t\t<EnableDefaultItems>false</EnableDefaultItems>\n\
         \t\t<PublishAot>true</PublishAot>\n\
         \t\t<NativeLib>Shared</NativeLib>\n\
         \t\t<StripSymbols>true</StripSymbols>\n\
         \t</PropertyGroup>\n\
         \t<ItemGroup>\n{references}\t</ItemGroup>\n\
         \t<ItemGroup>\n\
         \t\t<TrimmerRootDescriptor Include=\"{KEPT_FILE}\" />\n\
         \t\t<UnmanagedEntryPointsAssembly Include=\"Voxear.Core\" />\n\
         \t</ItemGroup>\n\
         </Project>\n"
    );
    Ok((project, descriptor))
}

/// Copies the library and the packages' list into a build's `Managed`
/// folder, where the player finds the scripts by name. Returns the
/// library's file name.
pub fn ship(library: &Path, assembly: &Path, managed: &Path) -> Result<String> {
    let name = library.file_name().context("the library has no name")?.to_string_lossy().into_owned();
    std::fs::copy(library, managed.join(&name)).with_context(|| format!("copying {}", library.display()))?;
    let list = assembly.with_file_name(PACKAGE_ASSEMBLIES);
    if list.is_file() {
        std::fs::copy(&list, managed.join(PACKAGE_ASSEMBLIES))
            .with_context(|| format!("copying {}", list.display()))?;
    }
    Ok(name)
}

/// Whether a file is a .NET assembly, holding IL a decompiler can read: a
/// Windows program or library with a CLR header. A native library, of
/// either platform, holds none.
pub fn holds_il(path: &Path) -> Result<bool> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let word = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let long = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if bytes.get(..2) != Some(b"MZ") {
        return Ok(false);
    }
    let Some(pe) = long(0x3c) else { return Ok(false) };
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Ok(false);
    }
    // The optional header follows the 20-byte file header; its data directories start 96 bytes in for PE32
    // and 112 for PE32+, and the 15th, at 14, is the CLR header's.
    let optional = pe + 24;
    let directories = match word(optional) {
        Some(0x10b) => optional + 96,
        Some(0x20b) => optional + 112,
        _ => return Ok(false),
    };
    let count = long(directories - 4).unwrap_or(0);
    let clr = directories + 14 * 8;
    Ok(count > 14 && long(clr).is_some_and(|rva| rva != 0) && long(clr + 4).is_some_and(|size| size != 0))
}

/// Every file under `folder` that holds IL.
pub fn files_with_il(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files_with_il(&path)?);
        } else if holds_il(&path)? {
            found.push(path);
        }
    }
    Ok(found)
}

/// .NET's name for a platform.
fn rid(platform: &str) -> &'static str {
    if platform.starts_with("windows") { "win-x64" } else { "linux-x64" }
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn on_path(program: &str) -> Option<PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(&file)).find(|path| path.is_file())
}

/// Whether Visual Studio's C++ tools are installed, as its installer's
/// `vswhere` finds them, which is how .NET's native compiler finds them too.
fn has_visual_cpp() -> bool {
    let Some(programs) = std::env::var_os("ProgramFiles(x86)") else { return false };
    let vswhere = Path::new(&programs).join("Microsoft Visual Studio/Installer/vswhere.exe");
    let found = Command::new(vswhere)
        .args([
            "-latest",
            "-prerelease",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        ])
        .args(["-property", "installationPath"])
        .output();
    found.is_ok_and(|output| output.status.success() && !output.stdout.trim_ascii().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_assembly_holds_il_and_a_native_library_does_not() {
        let dir = tempfile::tempdir().unwrap();
        // The smallest PE32+ with a CLR header, and the same without one.
        let mut assembly = vec![0u8; 0x200];
        assembly[..2].copy_from_slice(b"MZ");
        assembly[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        assembly[0x80..0x84].copy_from_slice(b"PE\0\0");
        let optional = 0x80 + 24;
        assembly[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        let directories = optional + 112;
        assembly[directories - 4..directories].copy_from_slice(&16u32.to_le_bytes());
        let mut native = assembly.clone();
        assembly[directories + 14 * 8..directories + 14 * 8 + 4].copy_from_slice(&0x2008u32.to_le_bytes());
        assembly[directories + 14 * 8 + 4..directories + 14 * 8 + 8].copy_from_slice(&0x48u32.to_le_bytes());
        std::fs::write(dir.path().join("Game.dll"), &assembly).unwrap();
        std::fs::write(dir.path().join("NativeScripts.dll"), &native).unwrap();
        std::fs::write(dir.path().join("NativeScripts.so"), b"\x7fELF").unwrap();
        assert!(holds_il(&dir.path().join("Game.dll")).unwrap());
        assert!(!holds_il(&dir.path().join("NativeScripts.dll")).unwrap());
        assert!(!holds_il(&dir.path().join("NativeScripts.so")).unwrap());
        assert_eq!(files_with_il(dir.path()).unwrap(), [dir.path().join("Game.dll")]);
    }
}
