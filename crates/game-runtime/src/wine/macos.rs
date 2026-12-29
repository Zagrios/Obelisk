//! Both macOS engines run Wine directly and share the prefix lifecycle.
//! Mach9 runs the game through FEX and keeps its Steam bridge outside
//! the signed Wine bundle.
use super::{
    Adapter, Additions, Config, Engine, Facts, Furnisher, Game, Graphics, Prerequisite, Program,
    Programs, overlay, prerequisites,
};
use crate::{
    launch::Error,
    supervisor::{Target, architecture::Architecture},
};
use obelisk_core::launch::LaunchTarget;
use std::{
    collections::HashMap,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The Wine Mono whose .NET registration the prefix holds.
const MONO: &str = "obelisk-mono";
/// The runtime's graphics backends whose DLLs the prefix holds placeholders
/// for, by folder name.
const BACKENDS: &str = "obelisk-graphics";
/// D3DMetal's DLLs in a runtime, beside Wine's own.
const D3DMETAL_DLLS: &str = "lib/d3dmetal";
/// DXMT's DLLs in a runtime, beside Wine's own.
const DXMT_DLLS: &str = "lib/dxmt";
/// Wine's own DLLs in a runtime.
const WINE_DLLS: &str = "lib/wine";
/// D3DMetal's NGX, which runs a game's DLSS on MetalFX, in a runtime, and
/// where the game's NGX looks for it in the prefix.
const NVNGX: &str = "lib/d3dmetal/x86_64-windows/nvngx.dll";
const PREFIX_NVNGX: &str = "drive_c/windows/system32/nvngx.dll";
/// The prefix's NVAPI. D3DMetal answers a game's NGX only while this is
/// Wine's placeholder: over the copy of D3DMetal's own that wineboot leaves
/// there, or over none, it erases the folder NGX is found by.
const PREFIX_NVAPI: &str = "drive_c/windows/system32/nvapi64.dll";
/// D3DMetal's own NVAPI in a runtime, which wineboot copies into the prefix.
const NVAPI: &str = "lib/d3dmetal/x86_64-windows/nvapi64.dll";
/// The placeholder Wine writes for a DLL it has no file for, 1032 bytes.
const WINE_PLACEHOLDER: &[u8] = include_bytes!("macos/wine-placeholder.dll");
/// Each architecture's DLLs in a runtime's folder, and where a prefix keeps
/// their placeholders.
const fn system_folders(engine: Engine) -> [(&'static str, &'static str); 2] {
    let native = match engine {
        Engine::Arm64 => "aarch64-windows",
        _ => "x86_64-windows",
    };
    [
        (native, "drive_c/windows/system32"),
        ("i386-windows", "drive_c/windows/syswow64"),
    ]
}

/// How much of a launch's log is searched for a DLL it did not find: Wine
/// stops a program for one as the program starts.
const LOADER_LOG_BYTES: u64 = 1024 * 1024;
/// D3DMetal's library, which its unix libraries load.
const D3DMETAL_FRAMEWORK: &str = "lib/external/D3DMetal.framework/D3DMetal";
/// The registry GStreamer keeps of the runtime's plugins.
const GSTREAMER_REGISTRY: &str = "obelisk-gstreamer-registry.bin";
/// Success, "a newer version is already installed" and "restart required".
const INSTALLED: [i32; 3] = [0, 1638, 3010];
/// DXMT's options, `key=value` each, separated by `;`.
const DXMT_CONFIG: &str = "DXMT_CONFIG";

/// The folder of the prefix where DXMT keeps the game's compiled shaders.
const DXMT_SHADER_CACHE: &str = "obelisk-dxmt-cache";
/// The game's application bundle, in its prefix.
const GAME_BUNDLE: &str = "obelisk-game.app";
/// Windows Installer's program in a prefix, which installs a package.
const WINDOWS_INSTALLER: &str = "drive_c/windows/system32/msiexec.exe";
/// The runtime's folder of Wine's loader and the ntdll.so it loads.
const WINE_UNIX: &str = "lib/wine/x86_64-unix";
/// Wine starts the game again from its bundle's loader, at this path.
const GAME_BUNDLE_VARIABLE: &str = "WINE_OBELISK_GAME_BUNDLE";

pub(super) enum MacWine {
    Rosetta,
    Arm64,
}

const ROSETTA: Facts = Facts {
    name: "wine-macos",
    // It ships with the Linux engine's host programs, in every runtime.
    input_service: Some("linux/engine/obelisk-input"),
    graphics: Graphics::D3DMetal,
    launcher_grace: None,
    reserved: super::Reserved {
        variables: &[
            "WINEPREFIX",
            "WINEDLLOVERRIDES",
            "WINEDEBUG",
            "WINEMSYNC",
            "WINE_LARGE_ADDRESS_AWARE",
            "ROSETTA_ADVERTISE_AVX",
            "DOTNET_EnableWriteXorExecute",
            "GST_PLUGIN_SYSTEM_PATH",
            "GST_REGISTRY",
            "CX_APPLEGPTK_LIBD3DSHARED_PATH",
            "D3DMETAL_FRAMEWORK_PATH",
            "WINEDLLPATH_PREPEND",
            super::PROCESS_RULES,
            process::AGILITY,
            process::EPIC_APP,
            process::EPIC_SIGNAL,
            process::EPIC_UPDATER,
            "WINEDLLPATH",
            "USER",
            "CX_ACTIVE_GRAPHICS_BACKEND",
            "D3DM_SUPPORT_DXR",
            "WINE_D3D_CONFIG",
            "D3DM_MAX_FPS",
            "DXMT_METALFX_SPATIAL_SWAPCHAIN",
            "WINE_OBELISK_EMULATE_MODES",
            super::SCROLL_PERCENT,
            "DXMT_SHADER_CACHE_PATH",
            GAME_BUNDLE_VARIABLE,
            "D3DM_ENABLE_METALFX",
            "CX_HIDE_BUILTIN_VERSION_RESOURCES",
            // The Game session adds these to the game's own.
            crate::input::SOCKET,
            crate::metal_hud::ENABLED,
            "MTL_HUD_LOG_ENABLED",
            "MTL_HUD_OPACITY",
            crate::metal_hud::DISABLE_MENU_BAR,
        ],
        dlls: &[
            "mscoree",
            "mshtml",
            "winemenubuilder.exe",
            "lsteamclient",
            "steamclient",
            "steamclient64",
        ],
    },
    programs: Programs::All,
};

static ARM64: Facts = Facts {
    name: "wine-arm64",
    input_service: None,
    graphics: Graphics::Dxmt,
    ..ROSETTA
};

/// Keep the engine before the installation name. A Steam branch called
/// "arm64" already gives Rosetta a prefix ending in "-arm64".
pub(super) fn arm_prefix(rosetta: &Path) -> std::io::Result<PathBuf> {
    let mut name = std::ffi::OsString::from("arm64-");
    name.push(
        rosetta
            .file_name()
            .ok_or(std::io::ErrorKind::InvalidInput)?,
    );
    Ok(rosetta.with_file_name(name))
}

impl Adapter for MacWine {
    fn facts(&self) -> &'static Facts {
        match self {
            Self::Rosetta => &ROSETTA,
            Self::Arm64 => &ARM64,
        }
    }

    fn architecture(&self, _settings: &crate::launch_settings::Settings) -> Architecture {
        match self {
            Self::Rosetta => Architecture::Intel,
            Self::Arm64 => Architecture::Arm64,
        }
    }

    fn runtime(&self, voile: &Path) -> Option<PathBuf> {
        match self {
            Self::Rosetta => crate::voile::runtime(voile),
            Self::Arm64 if mach9::supported() => crate::voile::arm64_runtime(voile),
            Self::Arm64 => None,
        }
    }

    fn libraries(&self, config: &Config) -> PathBuf {
        let [(native, _), _] = system_folders(config.settings.engine);
        config.runtime.join(WINE_DLLS).join(native)
    }

    fn prefix(&self, rosetta: &Path) -> Result<PathBuf, Error> {
        Ok(match self {
            Self::Rosetta => rosetta.to_owned(),
            Self::Arm64 => arm_prefix(rosetta)?,
        })
    }

    /// The prefix is created or updated for the runtime, the storefront
    /// furnishes it and its prerequisites run.
    fn ready(
        &self,
        config: &Config,
        locations: &crate::Locations,
        install: &Path,
        storefront: &dyn Furnisher,
    ) -> Result<(), Error> {
        let additions = storefront.additions();
        let bridge =
            matches!(self, Self::Arm64) && (additions.helper.is_some() || additions.steam_client);
        if bridge && !mach9::has_bridge(&config.runtime) {
            return Err(Error::WineUnavailable);
        }
        process::support(config)?;
        boot(config, &locations.home)?;
        if matches!(self, Self::Rosetta) {
            match nvngx(config) {
                Some(nvngx) => {
                    if update_pending(config) {
                        wineboot(config, &locations.home, "--update")?;
                    }
                    place_nvngx(config, &nvngx);
                }
                None => restore_nvapi(config),
            }
        }
        storefront.furnish_prefix(config)?;
        if bridge {
            mach9::prepare_steam(config, &locations.home)?;
        }
        if prerequisites::install(
            &config.prefix,
            install,
            &storefront.prerequisites_to_run()?,
            Some,
            |step, log| run_prerequisite(config, &locations.home, step, log),
        )? {
            // The game must not start while an installer's processes still run.
            wineserver(&config.runtime, &config.prefix, "-w")?;
        }
        match config.log.parent() {
            Some(logs) => Ok(crate::files::private_directory(logs)?),
            None => Err(Error::Storage),
        }
    }

    fn configure_overlay(
        &self,
        config: &Config,
        home: &Path,
        folder: Option<&Path>,
    ) -> Result<(), Error> {
        overlay::register(&config.prefix, folder, None, |args| {
            reg(config, home, args, overlay::TIMEOUT)
        })
    }

    fn target(
        &self,
        config: &Config,
        game: &Game<'_>,
        launched: &LaunchTarget,
        program: Program,
        additions: Additions,
        environment: HashMap<String, String>,
        shared: Option<&super::Shared<'_>>,
    ) -> Result<Target, Error> {
        let mut arguments: Vec<String> = additions.helper.map(str::to_owned).into_iter().collect();
        let mut environment = environment;
        environment.extend(self::environment(config));
        if config.settings.hide_avx {
            environment.remove("ROSETTA_ADVERTISE_AVX");
        }
        let program = match program {
            Program::Executable(program) => {
                let parent = process::apply(config, game.install, &program, &mut environment)?;
                if let Some(parent) = parent {
                    if !arguments.is_empty() {
                        return Err(Error::NotExecutable);
                    }
                    arguments.push(parent.to_string_lossy().into_owned());
                    arguments.push(super::windows_path(&program));
                } else {
                    arguments.push(program.to_string_lossy().into_owned());
                }
                program
            }
            // Windows Installer installs it, reading it through the Z:
            // drive; quitting asks Windows Installer to close.
            Program::Package(package) => {
                arguments.extend([
                    "msiexec".to_owned(),
                    "/i".to_owned(),
                    super::windows_path(&package),
                ]);
                config.prefix.join(WINDOWS_INSTALLER)
            }
        };
        arguments.extend(launched.arguments.iter().cloned());
        let name = super::app_name(game.title, &launched.executable);
        if matches!(self, Self::Rosetta)
            && let Some(bundle) = game_bundle(config, &name)
        {
            environment.insert(
                GAME_BUNDLE_VARIABLE.into(),
                bundle.to_string_lossy().into_owned(),
            );
        }
        // Its unix side reads the Mac's disk: each path is the Mac's own,
        // without the links Wine would resolve on its way there.
        if let Some(shared) = shared {
            let folder = shared.folder.canonicalize()?;
            let install = game.install.canonicalize()?;
            for (name, path) in shared.paths {
                let path = folder.join(path).to_string_lossy().into_owned();
                environment.insert((*name).to_owned(), path);
            }
            for name in shared.installation {
                let install = install.to_string_lossy().into_owned();
                environment.insert((*name).to_owned(), install);
            }
        }
        Ok(Target {
            executable: wine(config),
            arguments,
            working_directory: PathBuf::from(&launched.working_directory),
            environment,
            log: Some(config.log.clone()),
            installation: Some(game.install.to_owned()),
            program: Some(program),
        })
    }

    /// Wine for macOS reads it on the Mac's disk, through its Z: drive.
    fn private_file(
        &self,
        _config: &Config,
        name: &str,
        bytes: &[u8],
    ) -> Result<(tempfile::TempDir, String), Error> {
        let (directory, path) =
            crate::files::private_temp_file(&std::env::temp_dir(), "obelisk-", name, bytes)?;
        Ok((directory, super::windows_path(&path)))
    }

    /// Taskkill without /F posts WM_CLOSE to the windows of the game's
    /// program and of the processes it started, in the game's prefix and
    /// with its environment, which its Wine server must agree with.
    fn quit_command(
        &self,
        config: &Config,
        environment: &HashMap<String, String>,
        program: Option<&Path>,
        _pid: u32,
    ) -> Option<Command> {
        let mut command = Command::new(wine(config));
        command
            .args(["taskkill", "/T", "/IM"])
            .arg(program?.file_name()?)
            .env_clear()
            // Taskkill is no part of the game's app.
            .envs(
                environment
                    .iter()
                    .filter(|(name, _)| *name != GAME_BUNDLE_VARIABLE),
            );
        Some(command)
    }

    fn end_command(&self, config: &Config) -> Option<Command> {
        let mut command = Command::new(config.runtime.join("bin/wineserver"));
        command
            .arg("-k")
            .env_clear()
            .env("WINEPREFIX", &config.prefix);
        Some(command)
    }

    /// The prefix, and the folder of its Wine server, which Wine names after
    /// the prefix's device and inode.
    fn private_folders(
        &self,
        config: &Config,
        _environment: &HashMap<String, String>,
        _pid: Option<u32>,
    ) -> Vec<PathBuf> {
        use std::os::unix::fs::MetadataExt;
        let mut folders = vec![config.prefix.clone()];
        if let Ok(prefix) = fs::metadata(&config.prefix) {
            folders.push(PathBuf::from(format!(
                "/tmp/.wine-{}/server-{:x}-{:x}",
                prefix.uid(),
                prefix.dev(),
                prefix.ino()
            )));
        }
        folders
    }

    fn remove(
        &self,
        locations: &crate::Locations,
        prefix: &Path,
    ) -> Result<(), obelisk_core::installation::RemovalFailure> {
        // A Wine server lingers a few seconds after its game and would write
        // the registry back into the prefix.
        if prefix.is_dir()
            && let Some(runtime) = self.runtime(&locations.voile)
        {
            let _ = wineserver(&runtime, prefix, "-k");
        }
        super::remove_folder(prefix)
    }
}

fn wine(config: &Config) -> PathBuf {
    config.runtime.join("bin/wine")
}

/// The game's own application bundle in its prefix, named `name`, around a
/// clone of Wine's loader beside a link to the runtime's ntdll.so: macOS takes
/// the game's name, its category and whether Game Mode may come on from the
/// bundle's Info.plist, and only from the one on disk. Each file is written
/// again only once it differs, as after a runtime update, which the loader
/// must follow. None without the loader or when the bundle cannot be made:
/// the game then starts as before. No Frameworks or lib folder: D3DMetal
/// would look for its libraries there.
fn game_bundle(config: &Config, name: &str) -> Option<PathBuf> {
    if !config.prefix.is_absolute() {
        return None;
    }
    let unix = config.runtime.join(WINE_UNIX);
    let loader = fs::read(unix.join("wine")).ok()?;
    let bundle = config.prefix.join(GAME_BUNDLE);
    let contents = bundle.join("Contents");
    let macos = contents.join("MacOS");
    fs::create_dir_all(&macos).ok()?;
    let clone = macos.join("wine");
    if fs::read(&clone).ok().as_ref() != Some(&loader) {
        let _ = fs::remove_file(&clone);
        // A clone on APFS, as `cp -c` makes.
        fs::copy(unix.join("wine"), &clone).ok()?;
    }
    let ntdll = macos.join("ntdll.so");
    let library = unix.join("ntdll.so");
    if fs::read_link(&ntdll).ok().as_ref() != Some(&library) {
        let _ = fs::remove_file(&ntdll);
        std::os::unix::fs::symlink(&library, &ntdll).ok()?;
    }
    let id = config.prefix.file_name()?.to_string_lossy().into_owned();
    let plist = info_plist(name, &id, config.settings.game_mode);
    let info = contents.join("Info.plist");
    if fs::read(&info).ok().as_deref() != Some(plist.as_bytes()) {
        obelisk_core::write_atomic(&info, plist.as_bytes()).ok()?;
        // macOS reads a bundle's Info.plist again only once its folder is
        // newer than what it read.
        fs::File::open(&bundle)
            .and_then(|folder| folder.set_modified(std::time::SystemTime::now()))
            .ok()?;
    }
    Some(bundle)
}

/// The Info.plist of the bundle of a game named `name` in the prefix `id`,
/// whose Game Mode macOS may turn on when `game_mode`: Wine's own loader's,
/// in the games category.
fn info_plist(name: &str, id: &str, game_mode: bool) -> String {
    let id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let game_mode = if game_mode { "<true/>" } else { "<false/>" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleAllowMixedLocalizations</key><true/>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  <key>CFBundleExecutable</key><string>wine</string>
  <key>CFBundleIdentifier</key><string>com.zagrios.obelisk.rosetta.{id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleSignature</key><string>????</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
  <key>LSSupportsGameMode</key>{game_mode}
  <key>GCSupportsGameMode</key>{game_mode}
  <key>LSUIElement</key><string>1</string>
  <key>NSPrincipalClass</key><string>WineApplication</string>
</dict>
</plist>
"#
    )
}

/// winedbg printing the backtrace of every thread of every process in the
/// prefix, with the game's `environment`.
pub(super) fn backtrace_command(config: &Config, environment: &HashMap<String, String>) -> Command {
    let mut command = Command::new(wine(config));
    command
        .args(["winedbg", "--command", "bt all"])
        .env_clear()
        .envs(
            environment
                .iter()
                .filter(|(name, _)| *name != GAME_BUNDLE_VARIABLE),
        );
    command
}

/// D3DMetal's NGX in the runtime, when the game runs its DLSS on MetalFX
/// on Rosetta's Wine and the runtime has it.
pub(super) fn nvngx(config: &Config) -> Option<PathBuf> {
    (config.settings.engine == Engine::Rosetta
        && config.settings.graphics == Graphics::D3DMetal
        && !config.settings.compatibility
        && config.settings.options.dlss_on_metalfx
        && ships_nvngx(&config.runtime))
    .then(|| config.runtime.join(NVNGX))
}

/// Whether `runtime` has D3DMetal's NGX.
pub(super) fn ships_nvngx(runtime: &Path) -> bool {
    runtime.join(NVNGX).is_file()
}

/// Copies D3DMetal's NGX into the prefix, where D3DMetal points the game's
/// NGX: the prefix gets no placeholder for a DLL the runtime gained without
/// a new backend. And makes the prefix's NVAPI Wine's placeholder, without
/// which D3DMetal answers no NGX; Wine still loads D3DMetal's own NVAPI from
/// the runtime. A write that fails leaves the game without DLSS.
fn place_nvngx(config: &Config, nvngx: &Path) {
    let Ok(bytes) = fs::read(nvngx) else { return };
    for (placed, bytes) in [
        (PREFIX_NVNGX, bytes.as_slice()),
        (PREFIX_NVAPI, WINE_PLACEHOLDER),
    ] {
        let placed = config.prefix.join(placed);
        if fs::read(&placed).ok().as_deref() != Some(bytes) {
            let _ = obelisk_core::write_atomic(&placed, bytes);
        }
    }
}

/// Whether Wine updates the prefix as its next program starts, which puts
/// D3DMetal's own NVAPI back over the placeholder: Wine does so when the date
/// of the runtime's wine.inf is not the one the prefix keeps, as after each
/// new runtime.
fn update_pending(config: &Config) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(inf) = fs::metadata(config.runtime.join("share/wine/wine.inf")) else {
        return false;
    };
    let kept = fs::read_to_string(config.prefix.join(".update-timestamp")).unwrap_or_default();
    !kept.starts_with("disable") && kept.trim() != inf.mtime().to_string()
}

/// Puts D3DMetal's own NVAPI back where `place_nvngx` left Wine's
/// placeholder, as wineboot leaves the prefix, once the game runs without DLSS
/// on MetalFX. Its NGX stays in system32: D3DMetal hides it then.
fn restore_nvapi(config: &Config) {
    let placed = config.prefix.join(PREFIX_NVAPI);
    if fs::read(&placed).ok().as_deref() != Some(WINE_PLACEHOLDER) {
        return;
    }
    if let Ok(bytes) = fs::read(config.runtime.join(NVAPI)) {
        let _ = obelisk_core::write_atomic(&placed, &bytes);
    }
}

/// Whether the runtime is in place.
fn installed(config: &Config) -> bool {
    wine(config).is_file()
}

/// Released runtimes carry D3DMetal. When one does, CrossOver's Wine
/// preloads libd3dshared for D3DMetal's DLLs.
fn d3dmetal(config: &Config) -> Option<PathBuf> {
    let library = config.runtime.join("lib/external/libd3dshared.dylib");
    library.is_file().then_some(library)
}

/// The runtime's graphics backends, D3DMetal's DLLs then DXMT's, each in
/// its own folder beside Wine's. A runtime from before them has D3DMetal's
/// DLLs over Wine's own, and none.
fn backends(config: &Config) -> Vec<PathBuf> {
    dll_folders(config, &[D3DMETAL_DLLS, DXMT_DLLS])
}

/// The folders Wine searches before its own for the game's DLLs: its
/// backend's, then, behind D3DMetal, DXMT's for the 32-bit programs D3DMetal
/// does not run. None in compatibility mode, where Wine's own Direct3D
/// renders.
fn graphics_folders(config: &Config) -> Vec<PathBuf> {
    if config.settings.compatibility {
        return Vec::new();
    }
    match config.settings.graphics {
        Graphics::D3DMetal => backends(config),
        Graphics::Dxmt => dll_folders(config, &[DXMT_DLLS]),
    }
}

/// Those of the DLL `folders` the runtime carries.
fn dll_folders(config: &Config, folders: &[&str]) -> Vec<PathBuf> {
    folders
        .iter()
        .map(|folder| config.runtime.join(folder))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// The backend CrossOver's Wine is told renders, when the runtime carries
/// it: Wine reports the hardware scheduling D3D12 expects from D3DMetal
/// alone.
fn active_graphics(config: &Config) -> Option<&'static str> {
    if config.settings.compatibility {
        return None;
    }
    let carried = match config.settings.graphics {
        Graphics::D3DMetal => d3dmetal(config).is_some(),
        Graphics::Dxmt => config.runtime.join(DXMT_DLLS).is_dir(),
    };
    carried.then_some(config.settings.graphics.name())
}

/// The GStreamer plugins the runtime carries, which decode games' videos and
/// sounds through Media Foundation, DirectShow and WMReader.
fn gstreamer_plugins(config: &Config) -> Option<PathBuf> {
    let plugins = config.runtime.join("lib/gstreamer-1.0");
    plugins.is_dir().then_some(plugins)
}

/// Mono and the Epic parent are shared by both Mac engines, outside
/// Mach9's signed bundle, in the same Voile release as the selected Wine.
fn release_root(config: &Config) -> Option<&Path> {
    if config.settings.engine == Engine::Arm64 {
        config.runtime.parent()
    } else {
        Some(&config.runtime)
    }
}

fn mono(config: &Config) -> Option<PathBuf> {
    let arm = config.settings.engine == Engine::Arm64;
    fs::read_dir(release_root(config)?.join("share/wine/mono"))
        .ok()?
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("wine-mono-"))
        })
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && (!arm || mach9::has_mono(path)))
        .max()
}

const WITHOUT_MONO: &str = "mscoree,mshtml=;winemenubuilder.exe=d";

/// No Gecko installer prompt and no menu entries. .NET games run on the Wine
/// Mono a runtime carries; without it, mscoree stays off so that no Mono
/// installer prompt appears either. The profile's and the player's overrides
/// follow.
fn overrides(config: &Config) -> String {
    let own = if mono(config).is_some() {
        "mshtml=;winemenubuilder.exe=d"
    } else {
        WITHOUT_MONO
    };
    config.with_profile_overrides(own)
}

fn environment(config: &Config) -> HashMap<String, String> {
    let mut environment = HashMap::from([
        (
            "WINEPREFIX".to_owned(),
            config.prefix.to_string_lossy().into_owned(),
        ),
        ("WINEDLLOVERRIDES".to_owned(), overrides(config)),
        ("WINEDEBUG".to_owned(), config.debug_channels()),
        // Events, mutexes and semaphores become Mach semaphores instead of
        // wineserver requests. The server and every process of the prefix
        // must agree on it, so every Wine command sets it.
        ("WINEMSYNC".to_owned(), "1".to_owned()),
        // 32-bit games get 4 GB of address space, as on 64-bit Windows, even
        // when their executable does not ask for it.
        ("WINE_LARGE_ADDRESS_AWARE".to_owned(), "1".to_owned()),
    ]);
    if config.settings.engine == Engine::Arm64 {
        // Unlike CrossOver, Mach9 takes the Windows account from USER.
        // Cloud and the isolation of Documents both rely on this name.
        environment.insert("USER".into(), super::USER.into());
        environment.insert(
            "WINEDLLPATH".into(),
            config.runtime.join("bridge").to_string_lossy().into_owned(),
        );
    } else {
        // Rosetta hides AVX and AVX2 from CPUID unless asked. Its .NET
        // JIT also needs CrossOver's W^X workaround.
        environment.insert("ROSETTA_ADVERTISE_AVX".into(), "1".into());
        environment.insert("DOTNET_EnableWriteXorExecute".into(), "0".into());
    }
    // Only the runtime's plugins load, never a GStreamer installed on the Mac
    // or in the home, and the prefix keeps their registry.
    if let Some(plugins) = gstreamer_plugins(config) {
        environment.insert(
            "GST_PLUGIN_SYSTEM_PATH".into(),
            plugins.to_string_lossy().into_owned(),
        );
        environment.insert(
            "GST_REGISTRY".into(),
            config
                .prefix
                .join(GSTREAMER_REGISTRY)
                .to_string_lossy()
                .into_owned(),
        );
    }
    // CrossOver's Wine preloads libd3dshared whatever renders.
    if let Some(library) = d3dmetal(config) {
        environment.insert(
            "CX_APPLEGPTK_LIBD3DSHARED_PATH".into(),
            library.to_string_lossy().into_owned(),
        );
    }
    // Outside Apple's own layout, D3DMetal's unix libraries do not find their
    // framework by themselves.
    let framework = config.runtime.join(D3DMETAL_FRAMEWORK);
    if framework.is_file() {
        environment.insert(
            "D3DMETAL_FRAMEWORK_PATH".into(),
            framework.to_string_lossy().into_owned(),
        );
    }
    if let Some(folders) = search_path(&graphics_folders(config)) {
        environment.insert("WINEDLLPATH_PREPEND".into(), folders);
    }
    if let Some(active) = active_graphics(config) {
        environment.insert("CX_ACTIVE_GRAPHICS_BACKEND".into(), active.into());
    }
    if nvngx(config).is_some() {
        environment.insert("D3DM_ENABLE_METALFX".into(), "1".into());
    }
    if config.settings.compatibility {
        // wined3d renders through OpenGL, as for Direct3D 9 games.
        environment.insert("WINE_D3D_CONFIG".into(), "renderer=gl".into());
    } else if config.settings.graphics == Graphics::D3DMetal && !config.settings.options.ray_tracing
    {
        // Direct3D 12 offers DirectX Raytracing unless D3DMetal is told not to.
        environment.insert("D3DM_SUPPORT_DXR".into(), "0".into());
    }
    // DXMT upscales its swapchain's picture through MetalFX.
    if config.settings.metalfx_spatial {
        environment.insert("DXMT_METALFX_SPATIAL_SWAPCHAIN".into(), "1".into());
    }
    // winemac lists 640x480 and the other common modes the screen lacks,
    // and scales a full-screen game at one of them.
    if config.settings.emulate_modes {
        environment.insert("WINE_OBELISK_EMULATE_MODES".into(), "1".into());
    }
    environment.extend(super::scroll_percent(config));
    // DXMT keeps the game's compiled shaders in its prefix, which goes with
    // the game, instead of beside every other game's under one name.
    environment.insert(
        "DXMT_SHADER_CACHE_PATH".into(),
        config
            .prefix
            .join(DXMT_SHADER_CACHE)
            .to_string_lossy()
            .into_owned(),
    );
    // D3DMetal's own frame cap; DXMT's is in its options.
    if let Some(cap) = config.settings.frame_cap {
        environment.insert("D3DM_MAX_FPS".into(), cap.to_string());
    }
    // The profile's variables, then the player's, come last. Neither may set
    // one of Obelisk's own, save DXMT_CONFIG, whose options follow Obelisk's.
    environment.extend(config.settings.variables.clone());
    let given = config.settings.variables.get(DXMT_CONFIG);
    if let Some(options) = dxmt_config(&dxmt_options(config), given.map(String::as_str)) {
        environment.insert(DXMT_CONFIG.into(), options);
    }
    environment
}

/// Obelisk's own options for DXMT, as `key=value`. They apply behind
/// D3DMetal too, to the 32-bit programs DXMT renders there.
fn dxmt_options(config: &Config) -> Vec<String> {
    let mut options = Vec::new();
    // Metal paces each Present to the cap, with or without vsync.
    if let Some(cap) = config.settings.frame_cap {
        options.push(format!("d3d11.preferredMaxFrameRate={cap}"));
    }
    if config.settings.low_latency {
        options.push("dxgi.maxFrameLatency=1".to_owned());
    }
    options
}

/// One `DXMT_CONFIG` of Obelisk's `own` options and the `given` ones: the
/// profile's, or the player's, which replace the profile's whole. DXMT reads
/// them in order and keeps the last value of a key, so the given ones replace
/// Obelisk's own key by key rather than all of them.
fn dxmt_config(own: &[String], given: Option<&str>) -> Option<String> {
    let options: Vec<&str> = own
        .iter()
        .map(String::as_str)
        .chain(given)
        .filter(|options| !options.is_empty())
        .collect();
    (!options.is_empty()).then(|| options.join(";"))
}

/// `folders` as one search path, or `None` when there are none.
fn search_path(folders: &[PathBuf]) -> Option<String> {
    let folders: Vec<_> = folders
        .iter()
        .map(|folder| folder.to_string_lossy())
        .collect();
    (!folders.is_empty()).then(|| folders.join(":"))
}

/// Creates the prefix on first use, registers the runtime's Wine Mono in it,
/// and keeps its user folders apart from the Mac home.
fn boot(config: &Config, home: &Path) -> Result<(), Error> {
    if !installed(config) {
        return Err(Error::WineUnavailable);
    }
    crate::files::private_directory(&config.prefix)?;
    let created = !config.prefix.join("system.reg").is_file();
    if created {
        wineboot(config, home, "--init")?;
    }
    // wineboot installs Mono's .NET registration and a placeholder for every
    // DLL of the graphics backends when it creates a prefix: Wine loads a
    // DLL only through its placeholder, such as DXMT's winemetal. A prefix
    // created by a runtime without Mono or without one of the backends lacks
    // them: updating the prefix once adds them. It also brings back a
    // placeholder the last launch found missing.
    let backends = backends(config)
        .iter()
        .filter_map(|folder| folder.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let mono = mono(config);
    let bundled = mono
        .as_ref()
        .filter(|_| config.settings.engine == Engine::Rosetta)
        .and_then(|path| path.file_name()?.to_str())
        .map(str::to_owned);
    let records = [(MONO, bundled), (BACKENDS, Some(backends))];
    let stale: Vec<_> = records
        .into_iter()
        .filter_map(|(record, value)| Some((config.prefix.join(record), value?)))
        .filter(|(record, value)| fs::read_to_string(record).unwrap_or_default() != *value)
        .collect();
    if !stale.is_empty() || (!created && lost_placeholder(config)) {
        if !created {
            wineboot(config, home, "--update")?;
        }
        for (record, value) in stale {
            fs::write(record, value)?;
        }
    }
    if config.settings.engine == Engine::Arm64
        && let Some(path) = mono
    {
        mach9::prepare_mono(config, home, &path, created)?;
    }
    unlink_home_folders(&super::profile(&config.prefix))
}

/// Whether the last launch, whose log is still there, stopped on a DLL the
/// runtime carries and the prefix holds no placeholder for.
fn lost_placeholder(config: &Config) -> bool {
    let mut log = Vec::new();
    let read = fs::File::open(&config.log)
        .and_then(|file| file.take(LOADER_LOG_BYTES).read_to_end(&mut log));
    if read.is_err() {
        return false;
    }
    let mut folders = backends(config);
    folders.push(config.runtime.join(WINE_DLLS));
    String::from_utf8_lossy(&log)
        .lines()
        .filter_map(dll_not_found)
        .any(|dll| {
            system_folders(config.settings.engine)
                .iter()
                .any(|(architecture, placeholders)| {
                    let carried = |folder: &PathBuf| folder.join(architecture).join(&dll).is_file();
                    folders.iter().any(carried)
                        && !config.prefix.join(placeholders).join(&dll).exists()
                })
        })
}

/// The DLL's file name, when `line` of Wine's log says a program did not
/// find it.
pub(crate) fn dll_not_found(line: &str) -> Option<String> {
    if let Some((_, forward)) =
        line.split_once(":err:module:find_forwarded_export module not found for forward '")
    {
        let (module, _) = forward.split_once('.')?;
        return (!module.is_empty()
            && module
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .then(|| format!("{}.dll", module.to_ascii_lowercase()));
    }
    let (_, found) = line.split_once(":err:module:import_dll Library ")?;
    let (dll, _) = found.split_once(" (which is needed by ")?;
    (found.ends_with(") not found") && !dll.contains(['/', '\\'])).then(|| dll.to_ascii_lowercase())
}

/// Whether the runtime carries `dll`, which a prefix then holds a placeholder
/// for, in either architecture.
pub(super) fn carries(config: &Config, dll: &str) -> bool {
    let mut folders = backends(config);
    folders.push(config.runtime.join(WINE_DLLS));
    folders.iter().any(|folder| {
        system_folders(config.settings.engine)
            .iter()
            .any(|(architecture, _)| folder.join(architecture).join(dll).is_file())
    })
}

/// Runs wineboot in the prefix and waits until its server stops writing the
/// registry, which the game must not start before. Every backend's folder
/// comes first, so that the prefix gets a placeholder for each of their DLLs.
fn wineboot(config: &Config, home: &Path, argument: &str) -> Result<(), Error> {
    let mut environment = environment(config);
    if config.settings.engine == Engine::Arm64 {
        // Mach9's automatic installer looks for its own Mono version before
        // the prefix can point at Voile's copy. Register it after wineboot.
        environment.insert(
            "WINEDLLOVERRIDES".into(),
            config.with_profile_overrides(WITHOUT_MONO),
        );
    }
    if let Some(folders) = search_path(&backends(config)) {
        environment.insert("WINEDLLPATH_PREPEND".into(), folders);
    }
    let status = Command::new(wine(config))
        .args(["wineboot", argument])
        .env_clear()
        .envs(crate::native::environment(home))
        .envs(environment)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    let server = Command::new(config.runtime.join("bin/wineserver"))
        .arg("-w")
        .env_clear()
        .env("WINEPREFIX", &config.prefix)
        .status()?;
    if !status.success() || !server.success() {
        return Err(Error::StartFailed);
    }
    Ok(())
}

/// Games save into the profile's Documents and similar folders, which Cloud
/// syncs and never follows through links. A prefix created before the runtime
/// stopped linking them to the Mac home still holds those links: each becomes
/// an empty folder, and the Mac folder it pointed at stays untouched.
fn unlink_home_folders(profile: &Path) -> Result<(), Error> {
    for (folder, recreate) in [(profile.to_owned(), true), (profile.join("Desktop"), false)] {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_symlink() {
                fs::remove_file(entry.path())?;
                if recreate {
                    fs::create_dir(entry.path())?;
                }
            }
        }
    }
    Ok(())
}

/// Whether every program of `prerequisite` ran and reported success.
fn run_prerequisite(
    config: &Config,
    home: &Path,
    prerequisite: &Prerequisite,
    log: &fs::File,
) -> Result<bool, Error> {
    for (program, arguments) in &prerequisite.programs {
        let Ok(program) = program.canonicalize() else {
            return Ok(false);
        };
        let mut command = Command::new(wine(config));
        // Wine starts scripts only through cmd, which reads Windows paths.
        let script = program
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                matches!(extension.to_ascii_lowercase().as_str(), "cmd" | "bat")
            });
        if script {
            command
                .args(["cmd", "/c"])
                .arg(super::windows_path(&program));
        } else {
            command.arg(&program);
        }
        let mut environment = environment(config);
        // Wine's msvcp140, msvcp140_2 and vcruntime140_1 claim the version of
        // the newest Visual C++ runtime, so its installer keeps them over
        // Microsoft's. With their versions hidden, it installs Microsoft's,
        // which a game whose profile loads them native first then gets.
        if visual_cpp_installer(&program) {
            environment.insert("CX_HIDE_BUILTIN_VERSION_RESOURCES".into(), "1".into());
        }
        command
            .args(super::command_line(arguments))
            .current_dir(program.parent().unwrap_or(&config.prefix))
            .env_clear()
            .envs(crate::native::environment(home))
            .envs(environment)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);
        let code = super::wait(command.spawn()?, prerequisites::TIMEOUT)?;
        if code.is_none() {
            wineserver(&config.runtime, &config.prefix, "-k")?;
        }
        if !code.is_some_and(|code| INSTALLED.contains(&code)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether `program` installs a Visual C++ runtime, as Microsoft names its
/// installers: vc_redist or, before 2015, vcredist.
fn visual_cpp_installer(program: &Path) -> bool {
    program
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|name| name.starts_with("vc_redist") || name.starts_with("vcredist"))
}

/// Run reg.exe with the prefix's own Wine, bounding the wait for the
/// registry to reach disk as well as the command itself.
fn reg(
    config: &Config,
    home: &Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<(), Error> {
    let mut command = Command::new(wine(config));
    command
        .arg("reg")
        .args(args)
        .env_clear()
        .envs(crate::native::environment(home))
        .envs(environment(config));
    let mut server = Command::new(config.runtime.join("bin/wineserver"));
    server
        .arg("-w")
        .env_clear()
        .env("WINEPREFIX", &config.prefix);
    let result = super::run(command, timeout)?;
    if result.is_none() || super::run(server, timeout)?.is_none() {
        super::kill(config);
        return Err(Error::Storage);
    }
    if result == Some(0) {
        Ok(())
    } else {
        Err(Error::Storage)
    }
}

/// Waits for, or stops, the Wine server of `prefix`. Neither starts a server,
/// so no Wine setting is needed.
fn wineserver(runtime: &Path, prefix: &Path, argument: &str) -> Result<(), Error> {
    Command::new(runtime.join("bin/wineserver"))
        .arg(argument)
        .env_clear()
        .env("WINEPREFIX", prefix)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(())
}

pub(super) mod mach9;
pub(super) mod process;

#[cfg(test)]
mod tests;
