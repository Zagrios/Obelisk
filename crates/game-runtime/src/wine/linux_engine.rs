//! Voile's Linux engine. A Windows game whose anti-cheat supports Linux, such
//! as Rocket League's Easy Anti-Cheat, runs in voile-wine built for x86-64
//! Linux, which voile-lkd's engine executes in native macOS processes: the
//! anti-cheat then loads its Linux module. Only the games whose Launch settings
//! name the engine run there, by their profile's choice or their player's;
//! every other Windows game keeps Rosetta's Wine.
use super::{
    Adapter, Additions, Config, Facts, Furnisher, Game, Graphics, Prerequisite, Program, Programs,
    overlay, prerequisites,
};
use crate::{
    launch::Error,
    launch_settings::ControllerMode,
    supervisor::{Target, architecture::Architecture},
};
use obelisk_core::launch::LaunchTarget;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

mod libraries;
pub(crate) use libraries::missing as missing_libraries;

/// Starts the window server and Neptune's render server, then the game, and
/// ends them with it (see the script).
const LAUNCHER: &str = include_str!("linux_engine/launch.sh");
/// The private folder of the window server and the render server that the
/// launcher with `pid` started, in the temporary folder of its `environment`.
fn sockets(environment: &HashMap<String, String>, pid: u32) -> PathBuf {
    let root = environment
        .get("TMPDIR")
        .filter(|root| !root.is_empty())
        .map_or("/tmp", String::as_str);
    Path::new(root).join(format!("obelisk-engine-{pid}"))
}

/// The window server socket of the launcher with `pid`.
fn window_server(environment: &HashMap<String, String>, pid: u32) -> PathBuf {
    sockets(environment, pid).join("wsd.sock")
}

/// The launcher's variable that names the game in the menu bar, the Dock and
/// Cmd-Tab: its name in the store, or its program's file name without one.
pub(crate) const APP_NAME: &str = "OBELISK_APP_NAME";

/// The guest sees the installation here, and the prefix in its home. Every
/// folder above a mount must exist in the engine's root: Wine's CreateProcess
/// lists each folder of the program's path, and a folder the engine makes up
/// for a mount, such as /games for /games/game, cannot be handed to the Wine
/// server, which then ends the game.
const GAME: &str = "/opt/game";
const HOME: &str = "/home/user";
/// What a Game session shares with its game, beside the engine's own
/// sockets in `/run/obelisk`.
const SESSION: &str = "/run/obelisk-session";
/// The runtime's Steam folder, where linux64 holds Valve's Linux steamclient.
const STEAM: &str = "/opt/steam";
/// Wine's Z: drive sees the shared overlay here, regardless of the host path.
const EOS_OVERLAY: &str = "/opt/eos";
/// The runtime's guest libraries.
const LIBRARIES: &str = "/opt/obelisk";
/// The library that gives Valve's steamclient the macOS pid of its process.
const HOST_PID: &str = "steam-hostpid.so";
/// The prefix's folder in the guest's home.
const PREFIX: &str = "prefix";
/// Wine's own 64-bit DLLs, in the runtime.
const WINE_DLLS: &str = "wine/lib/wine/x86_64-windows";
/// Creating a prefix through the engine takes about a minute.
const BOOT_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Records, in a runtime, the macOS build Rosetta translated its D3DMetal for.
const TRANSLATED: &str = ".obelisk-d3dmetal-translated";
/// Translating D3DMetal takes about 8 seconds; one still running after this
/// long is abandoned, and the game pays for the rest.
const TRANSLATION_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// How long the launcher gets to stop its own servers on a Force Quit; it
/// gives them a second.
const LAUNCHER_GRACE: Duration = Duration::from_secs(2);

/// Voile's Linux engine.
pub(super) struct LinuxEngine;

static FACTS: Facts = Facts {
    name: "wine-linux",
    input_service: None,
    graphics: Graphics::Dxmt,
    launcher_grace: Some(LAUNCHER_GRACE),
    reserved: super::Reserved {
        variables: &[
            "HOME",
            "USER",
            "LOGNAME",
            "PATH",
            "LANG",
            "LC_ALL",
            "WINEPREFIX",
            "WINEARCH",
            "WINEDEBUG",
            "WINEDLLOVERRIDES",
            "VTEST_SOCKET_NAME",
            "NPT_DEBUG",
            "NPT_WSD_PACING",
            "NPT_MAX_FRAME_LATENCY",
            super::SCROLL_PERCENT,
            crate::input::CONTROLLER_MODE,
            // The launcher sets them for DXMT's render server alone.
            "DXMT_APP_NAME",
            "DXMT_SHADER_CACHE_PATH",
            "LD_PRELOAD",
        ],
        dlls: &[
            "mscoree",
            "mshtml",
            "winemenubuilder.exe",
            "d3d11",
            "dxgi",
            "d3d12",
        ],
    },
    programs: Programs::X86_64,
};

impl Adapter for LinuxEngine {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// The launcher, the engine and DXMT's render server are native
    /// programs. D3DMetal is an Intel library: the launcher starts the Intel
    /// render server for it, which does not start without Rosetta.
    fn architecture(&self, settings: &crate::launch_settings::Settings) -> Architecture {
        match settings.graphics {
            Graphics::Dxmt => Architecture::Arm64,
            Graphics::D3DMetal => Architecture::Intel,
        }
    }

    fn runtime(&self, voile: &Path) -> Option<PathBuf> {
        crate::voile::linux_runtime(voile)
    }

    fn libraries(&self, config: &Config) -> PathBuf {
        config.runtime.join(WINE_DLLS)
    }

    fn prefix(&self, rosetta: &Path) -> Result<PathBuf, Error> {
        prefix(rosetta)
    }

    /// The prefix is created through the engine on first use, lsteamclient
    /// is led to Valve's Linux steamclient for a storefront whose games reach
    /// it, the storefront furnishes the prefix, and Neptune's Direct3D goes
    /// into it before each launch. DirectX runs in the guest before the game.
    /// D3DMetal is translated before a game that renders with it starts.
    /// Fails with WineIncomplete, before the prefix is created too, when the
    /// runtime lost a library a launch takes from it: security software has
    /// taken Neptune's out of players' runtimes as Voile installed. A prefix
    /// such a runtime created lacks its copy of Neptune's for good, since
    /// Wine fills system32 once per release, so a prefix without it gets the
    /// runtime's.
    fn ready(
        &self,
        config: &Config,
        locations: &crate::Locations,
        install: &Path,
        storefront: &dyn Furnisher,
    ) -> Result<(), Error> {
        if !installed(config) {
            return Err(Error::WineUnavailable);
        }
        let missing = missing_libraries(&config.runtime);
        if !missing.is_empty() {
            crate::diagnostics::log(&format!("Wine is missing or cannot load {missing:?}"));
            return Err(Error::WineIncomplete);
        }
        crate::files::private_directory(home(&config.prefix)?)?;
        if !config.prefix.join("system.reg").is_file() {
            boot(config)?;
        }
        if storefront.additions().steam_client {
            link_steam_client(config)?;
        }
        storefront.furnish_prefix(config)?;
        libraries::furnish(config)?;
        prerequisites::install(
            &config.prefix,
            install,
            &storefront.prerequisites_to_run()?,
            silent_directx,
            |program, log| run_directx(config, install, program, log),
        )?;
        match config.log.parent() {
            Some(logs) => crate::files::private_directory(logs)?,
            None => return Err(Error::Storage),
        }
        translate_d3dmetal(config, &locations.helpers);
        Ok(())
    }

    fn configure_overlay(
        &self,
        config: &Config,
        _home: &Path,
        folder: Option<&Path>,
    ) -> Result<(), Error> {
        let run = |args: &[&str]| reg(config, args, overlay::TIMEOUT);
        overlay::register(&config.prefix, folder, Some(EOS_OVERLAY), run)?;
        if folder.is_some() {
            let fonts = Path::new("/System/Library/Fonts/Supplemental");
            if let Err(error) = overlay::install_fonts(&config.prefix, fonts, run) {
                crate::diagnostics::log(&format!("Could not prepare Epic overlay fonts ({error})"));
            }
        }
        Ok(())
    }

    /// The game starts through the engine's launcher, in a guest the
    /// storefront completes. The menu bar, the Dock and Cmd-Tab show its
    /// title, or the program's file name without one.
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
        // Only Rosetta's Wine installs a package, as it runs every installer.
        let Program::Executable(program) = program else {
            return Err(Error::NotExecutable);
        };
        let guest = Guest::of(config, additions.steam_client);
        let executable = guest_path(game.install, &program).ok_or(Error::NotExecutable)?;
        let mut environment = environment;
        environment.insert(
            APP_NAME.to_owned(),
            super::app_name(game.title, &launched.executable),
        );
        let install = game.install.canonicalize()?;
        let working_directory = guest_path(&install, Path::new(&launched.working_directory))
            .unwrap_or_else(|| GAME.to_owned());
        let mut arguments = vec![
            "-c".to_owned(),
            LAUNCHER.to_owned(),
            "obelisk-linux-engine".to_owned(),
            config.runtime.to_string_lossy().into_owned(),
            home(&config.prefix)?.to_string_lossy().into_owned(),
            install.to_string_lossy().into_owned(),
            working_directory,
            "--graphics".to_owned(),
            config.settings.graphics.name().to_owned(),
        ];
        // Without it, the window server shows all of the screen's pixels.
        if config.settings.render_percent != crate::launch_settings::FULL_RENDER_PERCENT {
            arguments.push("--render-percent".to_owned());
            arguments.push(config.settings.render_percent.to_string());
        }
        // Without it, macOS turns Game Mode on while the game is full screen.
        if !config.settings.game_mode {
            arguments.extend(["--game-mode".to_owned(), "off".to_owned()]);
        }
        if let Some(cap) = config.settings.frame_cap {
            arguments.extend(["--frame-rate".to_owned(), cap.to_string()]);
        }
        if let Some(mode) = config.settings.controller_mode {
            let value = match mode {
                ControllerMode::UsbEdge => "usb-edge",
                ControllerMode::DualSense => "dualsense",
            };
            arguments.extend(["--controller-mode".to_owned(), value.to_owned()]);
        }
        // DXMT picks its fixes for a game by its program's name, which its
        // render server, outside the guest, cannot see.
        if let Some(name) = program.file_name() {
            arguments.extend(["--program".to_owned(), name.to_string_lossy().into_owned()]);
        }
        for (path, folder) in &guest.binds {
            arguments.push("--bind".to_owned());
            arguments.push(format!("{path}={}:ro", folder.display()));
        }
        let variables = guest_environment(config).into_iter().chain(
            guest
                .environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone())),
        );
        for (name, value) in variables {
            arguments.push("--env".to_owned());
            arguments.push(format!("{name}={value}"));
        }
        // The guest sees the session's folder at a place of its own, and
        // connects to the sockets it holds: the folder is not read-only.
        if let Some(shared) = shared {
            arguments.push("--bind".to_owned());
            arguments.push(format!(
                "{SESSION}={}",
                shared.folder.canonicalize()?.display()
            ));
            for (name, path) in shared.paths {
                arguments.push("--env".to_owned());
                arguments.push(format!("{name}={SESSION}/{}", path.display()));
            }
            for name in shared.installation {
                arguments.push("--env".to_owned());
                arguments.push(format!("{name}={GAME}"));
            }
        }
        // The launcher hands the guest the variables the storefront's games
        // get from their session, which exist only once the game starts.
        for name in additions.passed {
            arguments.push("--pass".to_owned());
            arguments.push((*name).to_owned());
        }
        arguments.push("--".to_owned());
        arguments.extend(additions.helper.map(str::to_owned));
        arguments.push(executable);
        arguments.extend(launched.arguments.iter().cloned());
        Ok(Target {
            executable: "/bin/bash".into(),
            arguments,
            working_directory: install.clone(),
            environment,
            log: Some(config.log.clone()),
            installation: Some(install),
            program: Some(program),
        })
    }

    /// The guest cannot see the Mac's disk, so the file goes into the
    /// prefix's C: drive.
    fn private_file(
        &self,
        config: &Config,
        name: &str,
        bytes: &[u8],
    ) -> Result<(tempfile::TempDir, String), Error> {
        let drive = config.prefix.join("drive_c");
        let (directory, _) = crate::files::private_temp_file(&drive, ".obelisk-", name, bytes)?;
        let folder = directory
            .path()
            .file_name()
            .ok_or(Error::Storage)?
            .to_string_lossy()
            .into_owned();
        Ok((directory, format!("C:\\{folder}\\{name}")))
    }

    /// The window server asks every window of the game to close, as its own
    /// Quit menu does; a game that shows no window yet is asked nothing.
    fn quit_command(
        &self,
        config: &Config,
        environment: &HashMap<String, String>,
        _program: Option<&Path>,
        pid: u32,
    ) -> Option<Command> {
        let mut command = Command::new(config.runtime.join("engine/wsdctl"));
        command
            .arg(window_server(environment, pid))
            .args(["window", "quit"])
            .env_clear();
        Some(command)
    }

    fn end_command(&self, _config: &Config) -> Option<Command> {
        // The engine's processes follow its launcher, which the session stops
        // or kills.
        None
    }

    /// The guest's home, and once the launcher runs, its servers' folder.
    fn private_folders(
        &self,
        config: &Config,
        environment: &HashMap<String, String>,
        pid: Option<u32>,
    ) -> Vec<PathBuf> {
        let mut folders = home(&config.prefix)
            .map(|home| vec![home.to_owned()])
            .unwrap_or_default();
        if let Some(pid) = pid {
            folders.push(sockets(environment, pid));
        }
        folders
    }

    fn remove(
        &self,
        _locations: &crate::Locations,
        prefix: &Path,
    ) -> Result<(), obelisk_core::installation::RemovalFailure> {
        use obelisk_core::installation::RemovalFailure;
        super::remove_folder(home(prefix).map_err(|_| RemovalFailure::Unsafe(prefix.to_owned()))?)
    }
}

/// The engine's prefix of the installation whose Rosetta prefix is
/// `rosetta`: its own folder beside it, the prefix inside, since the guest
/// sees that folder as its home.
fn prefix(rosetta: &Path) -> Result<PathBuf, Error> {
    let name = rosetta.file_name().ok_or(Error::Storage)?;
    let mut home = name.to_owned();
    home.push("-linux");
    Ok(rosetta.with_file_name(home).join(PREFIX))
}

/// The guest's home of an engine prefix.
fn home(prefix: &Path) -> Result<&Path, Error> {
    prefix.parent().ok_or(Error::Storage)
}

/// Whether the runtime is in place.
fn installed(config: &Config) -> bool {
    config.runtime.join("engine/fexdarwin-run").is_file()
}

/// What every Wine command of the engine runs with in the guest, then the
/// variables the game's profile adds. Wine takes its Windows locale from the
/// guest's `LC_ALL`, and only from it: not from `LANG`, nor from the
/// `WINEUSERLOCALE` its own sources name. The guest holds no locale but
/// `C.utf8`, which Wine does not need. The locale is the player's, from the
/// launch settings: a supervisor, which builds the target of an Epic or GOG
/// game, starts with no environment to read it from.
fn guest_environment(config: &Config) -> Vec<(String, String)> {
    let locale = config
        .settings
        .locale
        .as_deref()
        .map(|locale| ("LC_ALL".to_owned(), format!("{locale}.UTF-8")));
    let own = [
        ("HOME", HOME.into()),
        ("USER", "user".into()),
        ("LOGNAME", "user".into()),
        ("PATH", "/opt/wine/bin:/usr/bin:/bin".into()),
        ("LANG", "en_US.UTF-8".into()),
        ("WINEPREFIX", format!("{HOME}/{PREFIX}")),
        ("WINEARCH", "win64".into()),
        ("WINEDEBUG", config.debug_channels()),
        (
            "WINEDLLOVERRIDES",
            config
                .with_profile_overrides("mscoree,mshtml=;winemenubuilder.exe=d;d3d11,dxgi,d3d12=n"),
        ),
        ("VTEST_SOCKET_NAME", "/run/obelisk/vtest.sock".into()),
        ("NPT_DEBUG", "force_vtest".into()),
    ];
    // wsd holds a game to its frame cap: Neptune's swapchain waits for it
    // even without vsync, and OpenGL asks for the same rate through
    // WINE_GL_FRAME_LOCK, which reads a value under 20 as a divisor.
    let frame_cap = config.settings.frame_cap.into_iter().flat_map(|cap| {
        let gl_frame_lock = (cap >= 20).then(|| ("WINE_GL_FRAME_LOCK".to_owned(), cap.to_string()));
        std::iter::once(("NPT_WSD_PACING".to_owned(), "latch".to_owned())).chain(gl_frame_lock)
    });
    // Neptune's swapchain lets the game queue one frame ahead, not three.
    let low_latency = config
        .settings
        .low_latency
        .then(|| ("NPT_MAX_FRAME_LATENCY".to_owned(), "1".to_owned()));
    own.into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .chain(frame_cap)
        .chain(low_latency)
        .chain(super::scroll_percent(config))
        .chain(locale)
        .chain(config.settings.variables.clone())
        .collect()
}

/// Where the guest sees `path`, a file or folder inside `install`.
fn guest_path(install: &Path, path: &Path) -> Option<String> {
    let root = install.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    let relative = path.strip_prefix(&root).ok()?;
    Some(match relative.as_os_str().is_empty() {
        true => GAME.to_owned(),
        false => format!("{GAME}/{}", relative.to_string_lossy()),
    })
}

/// The headless guest can run Microsoft's silent DirectX setup. Other
/// installers may need a window server, .NET or paths on the host.
fn silent_directx(step: &Prerequisite) -> Option<&Path> {
    let [(program, arguments)] = step.programs.as_slice() else {
        return None;
    };
    let arguments = super::command_line(arguments);
    let [argument] = arguments.as_slice() else {
        return None;
    };
    (program.file_name()?.eq_ignore_ascii_case("dxsetup.exe")
        && argument.eq_ignore_ascii_case("/silent"))
    .then_some(program.as_path())
}

fn run_directx(
    config: &Config,
    install: &Path,
    program: &Path,
    log: &fs::File,
) -> Result<bool, Error> {
    let Some(program) = guest_path(install, program) else {
        return Ok(false);
    };
    let Some((folder, _)) = program.rsplit_once('/') else {
        return Ok(false);
    };
    // Keep the program path out of shell syntax. Wait for the installer's
    // children before the timeout wrapper tears down the guest.
    let status = guest(config, Some(install), folder, prerequisites::TIMEOUT)?
        .args([
            "/bin/sh", "-c",
            r#"/opt/wine/bin/wine "$1" /silent; result=$?; /opt/wine/bin/wineserver -w && exit "$result""#,
            "directx", &program,
        ])
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .status()?;
    Ok(status.success())
}

/// Run reg.exe in the prefix's guest, passing its arguments outside the
/// shell script. Wine flushes the registry when the server exits.
fn reg(config: &Config, args: &[&str], timeout: Duration) -> Result<(), Error> {
    let status = guest(config, None, HOME, timeout)?
        .args([
            "/bin/sh",
            "-c",
            r#"wineserver -p0; wine reg "$@"; result=$?; wineserver -w && exit "$result""#,
            "reg",
        ])
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Storage)
    }
}

/// A bounded Wine command. The timeout wrapper owns every guest process,
/// including any descendants still running when the command exits.
fn guest(
    config: &Config,
    install: Option<&Path>,
    cwd: &str,
    timeout: Duration,
) -> Result<Command, Error> {
    let engine = config.runtime.join("engine");
    let mut command = Command::new(engine.join("run-with-timeout.sh"));
    command
        .arg(timeout.as_secs().to_string())
        .arg(engine.join("fexdarwin-run"))
        .args(["--cwd", cwd]);
    for (name, value) in guest_environment(config) {
        command.arg("--env").arg(format!("{name}={value}"));
    }
    command
        .env_clear()
        .env("FEXDARWIN_LKD", "1")
        .env("FEXDARWIN_ROOT", config.runtime.join("root"))
        .env("FEXDARWIN_ROOT_RO", "1")
        .env("FEXDARWIN_BIND", binds(config, install)?)
        .stdin(Stdio::null());
    Ok(command)
}

fn boot(config: &Config) -> Result<(), Error> {
    let status = guest(config, None, HOME, BOOT_TIMEOUT)?
        .args([
            "/bin/sh",
            "-c",
            "/opt/wine/bin/wine wineboot --init; /opt/wine/bin/wineserver -w",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() || !config.prefix.join("system.reg").is_file() {
        return Err(Error::StartFailed);
    }
    Ok(())
}

/// The engine's folders as the guest sees them; a launch adds the game.
fn binds(config: &Config, install: Option<&Path>) -> Result<String, Error> {
    let mut binds = vec![
        format!("/opt/wine={}:ro", config.runtime.join("wine").display()),
        format!("{HOME}={}", home(&config.prefix)?.display()),
    ];
    if let Some(install) = install {
        binds.push(format!("{GAME}={}", install.display()));
    }
    Ok(binds.join(";"))
}

/// Has Rosetta translate D3DMetal and the Intel render server before the
/// first game of `config` that renders with D3DMetal. The render server
/// loads D3DMetal when its game first asks for Direct3D, and translating it
/// then holds the game about 7 seconds, long enough for Easy Anti-Cheat to
/// give up. Rosetta keeps a translation per file until macOS updates, so it
/// runs once per runtime and macOS build, through Obelisk's Intel helper in
/// `helpers`. A failure only leaves the cost to the game.
fn translate_d3dmetal(config: &Config, helpers: &Path) {
    if config.settings.graphics != Graphics::D3DMetal {
        return;
    }
    let (Some(system), Some(release)) = (macos_build(), config.runtime.parent()) else {
        return;
    };
    let record = config.runtime.join(TRANSLATED);
    if fs::read_to_string(&record).is_ok_and(|translated| translated == system) {
        return;
    }
    let server = config.runtime.join("graphics/x86_64");
    // Each server is translated as it starts, and stops at an unknown option.
    for program in ["bin/virgl_test_server", "libexec/virgl_render_server"] {
        let mut command = Command::new(server.join(program));
        command.arg("--obelisk-translate");
        quietly(command);
    }
    let mut command = Command::new(helpers.join(crate::package::SDK_INTEL));
    command
        .arg("warm-d3dmetal")
        .arg(server.join("lib/libd3dmetal-native.dylib"))
        .arg(release.join("lib/external/D3DMetal.framework"));
    if quietly(command) == Some(0) {
        let _ = obelisk_core::write_atomic(&record, system.as_bytes());
    }
}

/// The exit code of `command`, run without input or output, or `None` when
/// it could not start or outlasted `TRANSLATION_TIMEOUT`.
fn quietly(mut command: Command) -> Option<i32> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    super::wait(child, TRANSLATION_TIMEOUT).ok().flatten()
}

/// The running macOS build, such as `25A354`.
fn macos_build() -> Option<String> {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "kern.osversion"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let build = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !build.is_empty()).then_some(build)
}

/// Leads lsteamclient to Valve's Linux steamclient: it loads the library the
/// guest home's .steam/sdk64 leads to, here the runtime's, which the guest
/// sees in /opt/steam.
fn link_steam_client(config: &Config) -> Result<(), Error> {
    let steam = home(&config.prefix)?.join(".steam");
    crate::files::private_directory(&steam)?;
    let link = steam.join("sdk64");
    let client = Path::new(STEAM).join("linux64");
    match fs::read_link(&link) {
        Ok(current) if current == client => return Ok(()),
        Ok(_) => fs::remove_file(&link)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        // Something that is not a link stands there.
        Err(_) => return Err(Error::Storage),
    }
    std::os::unix::fs::symlink(client, link)?;
    Ok(())
}

/// What a storefront's games need in the guest beyond Wine's own.
#[derive(Debug, Default)]
struct Guest {
    /// Runtime folders the guest sees, read-only, by their guest path.
    binds: Vec<(&'static str, PathBuf)>,
    environment: Vec<(&'static str, String)>,
}

impl Guest {
    /// The guest of a storefront's games. When they reach Valve's steamclient,
    /// lsteamclient finds Valve's Linux steamclient in the runtime. Steam's
    /// engine drops a client whose pid is not a live macOS process: a runtime
    /// that carries steam-hostpid.so has it preloaded in every guest process,
    /// where it gives that pid to Valve's steamclient alone.
    fn of(config: &Config, steam_client: bool) -> Self {
        let mut guest = Self::default();
        // An optional mount that disappeared after preparation would prevent
        // the guest itself from starting.
        if let Some(folder) = &config.eos_overlay
            && folder.is_absolute()
            && folder.to_str().is_some_and(|path| !path.contains(';'))
            && obelisk_core::install::existing_plain_directory(folder).unwrap_or(false)
        {
            guest.binds.push((EOS_OVERLAY, folder.clone()));
            // Chromium's GPU compositor requires cross-process NT handles.
            // Its web fonts also leave names blank under Wine. Use software
            // painting and local fonts only for the mounted renderers.
            let rules = epic_kit::overlay::RENDERERS.map(|name| {
                let image = format!("{}/{name}", EOS_OVERLAY.trim_start_matches('/'));
                crate::profile::Processes::row(
                    &image,
                    None,
                    "--disable-gpu --disable-gpu-compositing --disable-remote-fonts",
                )
            });
            guest
                .environment
                .push((super::PROCESS_RULES, rules.join("\n")));
        }
        if !steam_client {
            return guest;
        }
        guest.binds.push((STEAM, config.runtime.join("steam")));
        let libraries = config.runtime.join("guest");
        if libraries.join(HOST_PID).is_file() {
            guest.binds.push((LIBRARIES, libraries));
            guest
                .environment
                .push(("LD_PRELOAD", format!("{LIBRARIES}/{HOST_PID}")));
        }
        guest
    }
}

#[cfg(test)]
pub(super) mod tests;
