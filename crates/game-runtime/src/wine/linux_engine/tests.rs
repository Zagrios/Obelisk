use super::*;
use crate::launch_settings::Settings;
use crate::wine;
use crate::wine::tests::{installation, pe, target as launch_target};

fn linux_config(root: &Path) -> wine::Config {
    wine::Config {
        runtime: root.join("runtime"),
        prefix: root.join("Prefixes/game-linux/prefix"),
        log: root.join("logs/wine-game.log"),
        settings: Settings {
            engine: wine::Engine::Linux,
            graphics: wine::Graphics::Dxmt,
            ..Settings::default()
        },
    }
}

/// A game installed in `install`, without a store title.
fn game(install: &Path) -> wine::Game<'_> {
    wine::Game { install, title: "" }
}

/// A storefront that adds nothing.
struct Plain;
impl wine::Storefront for Plain {
    fn prerequisites(&self) -> Result<Vec<wine::Prerequisite>, Error> {
        Ok(Vec::new())
    }
}

/// A storefront whose games start behind steam.exe and reach Valve's
/// steamclient, as Steam's do.
struct SteamClient;
impl wine::Storefront for SteamClient {
    const HELPER: Option<&'static str> = Some(r"C:\windows\system32\steam.exe");
    const PASSED: &'static [&'static str] = &["SteamAppId", "Steam3Master"];
    const STEAM_CLIENT: bool = true;
    fn prerequisites(&self) -> Result<Vec<wine::Prerequisite>, Error> {
        Ok(Vec::new())
    }
}

/// The values of every `option` pair in the launcher's arguments.
pub(crate) fn options<'a>(target: &'a Target, option: &str) -> Vec<&'a str> {
    let separator = target
        .arguments
        .iter()
        .position(|argument| argument == "--")
        .unwrap();
    target.arguments[7..separator]
        .chunks(2)
        .filter(|pair| pair[0] == option)
        .map(|pair| pair[1].as_str())
        .collect()
}

/// What the launcher starts in the guest: the program and its arguments.
pub(crate) fn guest_command(target: &Target) -> &[String] {
    let separator = target
        .arguments
        .iter()
        .position(|argument| argument == "--")
        .unwrap();
    &target.arguments[separator + 1..]
}

#[test]
fn the_engine_keeps_its_prefix_in_its_own_folder_beside_rosetta_s() {
    let rosetta = Path::new("/library/Prefixes/epic-game-Windows");
    let prefix = prefix(rosetta).unwrap();
    assert_eq!(
        prefix,
        Path::new("/library/Prefixes/epic-game-Windows-linux/prefix")
    );
    assert_eq!(
        home(&prefix).unwrap(),
        Path::new("/library/Prefixes/epic-game-Windows-linux")
    );
}

#[test]
fn a_game_starts_through_the_native_launcher_with_guest_paths() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(install.join("Binaries/Win64")).unwrap();
    let executable = install.join("Binaries/Win64/Game.exe");
    fs::write(&executable, pe()).unwrap();
    let config = linux_config(&root);
    let mut environment = HashMap::new();
    environment.insert("HOME".to_owned(), "/Users/player".to_owned());

    let target = wine::target::<Plain>(
        &config,
        &game(&install),
        &launch_target(&executable, &["-AUTH_TYPE=exchangecode"]),
        environment,
        None,
    )
    .unwrap();

    assert_eq!(target.executable, Path::new("/bin/bash"));
    assert_eq!(target.arguments[0], "-c");
    assert_eq!(target.arguments[1], LAUNCHER);
    assert_eq!(
        target.arguments[3..7],
        [
            root.join("runtime").to_string_lossy().into_owned(),
            root.join("Prefixes/game-linux")
                .to_string_lossy()
                .into_owned(),
            install.to_string_lossy().into_owned(),
            "/opt/game/Binaries/Win64".to_owned(),
        ]
    );
    assert_eq!(
        guest_command(&target),
        [
            "/opt/game/Binaries/Win64/Game.exe",
            "-AUTH_TYPE=exchangecode"
        ]
    );
    assert!(options(&target, "--env").contains(&"WINEPREFIX=/home/user/prefix"));
    assert_eq!(options(&target, "--graphics"), ["dxmt"]);
    // Only a storefront's guest sees more of the runtime.
    assert!(options(&target, "--bind").is_empty());
    assert!(options(&target, "--pass").is_empty());
    assert_eq!(target.environment["HOME"], "/Users/player");
    // Without a title, the Dock names the game after its program.
    assert_eq!(target.environment[APP_NAME], "Game");
    assert_eq!(target.log, Some(config.log.clone()));
}

#[test]
fn a_d3dmetal_game_asks_the_launcher_for_the_d3dmetal_render_server() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    let config = linux_config(&root);
    let config = wine::Config {
        settings: Settings {
            graphics: wine::Graphics::D3DMetal,
            ..config.settings.clone()
        },
        ..config
    };

    let target = wine::target::<Plain>(
        &config,
        &game(&install),
        &launch_target(&install.join("Game.exe"), &[]),
        HashMap::new(),
        None,
    )
    .unwrap();

    assert_eq!(options(&target, "--graphics"), ["d3dmetal"]);
}

#[test]
fn a_render_resolution_below_all_pixels_follows_the_graphics_pair_to_the_launcher() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    let config = linux_config(&root);
    let started = |render_percent| {
        let config = wine::Config {
            settings: Settings {
                render_percent,
                ..config.settings.clone()
            },
            ..config.clone()
        };
        wine::target::<Plain>(
            &config,
            &game(&install),
            &launch_target(&install.join("Game.exe"), &[]),
            HashMap::new(),
            None,
        )
        .unwrap()
    };

    let (full, half) = (started(100), started(50));

    // A launch without a choice is the launcher's arguments of before.
    assert!(options(&full, "--render-percent").is_empty());
    assert_eq!(options(&half, "--render-percent"), ["50"]);
    assert_eq!(
        half.arguments[7..11],
        ["--graphics", "dxmt", "--render-percent", "50"]
    );
    let mut without = half.arguments.clone();
    without.drain(9..11);
    assert_eq!(without, full.arguments);
}

#[test]
fn game_mode_kept_off_reaches_the_launcher() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    let mut config = linux_config(&root);
    let mut started = |game_mode| {
        config.settings.game_mode = game_mode;
        wine::target::<Plain>(
            &config,
            &game(&install),
            &launch_target(&install.join("Game.exe"), &[]),
            HashMap::new(),
            None,
        )
        .unwrap()
    };

    let (on, off) = (started(true), started(false));

    assert!(options(&on, "--game-mode").is_empty());
    assert_eq!(options(&off, "--game-mode"), ["off"]);
}

#[test]
fn a_frame_cap_reaches_the_window_server_and_holds_the_guest_s_frames_to_it() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    let mut config = linux_config(&root);
    let mut started = |frame_cap, variables: &[(&str, &str)]| {
        config.settings.frame_cap = frame_cap;
        config.settings.variables = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        wine::target::<Plain>(
            &config,
            &game(&install),
            &launch_target(&install.join("Game.exe"), &[]),
            HashMap::new(),
            None,
        )
        .unwrap()
    };

    let uncapped = started(None, &[]);
    assert!(options(&uncapped, "--frame-rate").is_empty());
    assert!(
        !options(&uncapped, "--env")
            .iter()
            .any(|variable| variable.starts_with("NPT_WSD_PACING=")
                || variable.starts_with("WINE_GL_FRAME_LOCK="))
    );

    let capped = started(Some(48), &[]);
    assert_eq!(options(&capped, "--frame-rate"), ["48"]);
    let variables = options(&capped, "--env");
    assert!(variables.contains(&"NPT_WSD_PACING=latch"), "{variables:?}");
    assert!(
        variables.contains(&"WINE_GL_FRAME_LOCK=48"),
        "{variables:?}"
    );
    // The OpenGL frame lock would read 15 as a divisor.
    let slow = started(Some(15), &[]);
    let variables = options(&slow, "--env");
    assert!(variables.contains(&"NPT_WSD_PACING=latch"), "{variables:?}");
    assert!(
        !variables
            .iter()
            .any(|variable| variable.starts_with("WINE_GL_FRAME_LOCK=")),
        "{variables:?}"
    );

    // A profile's OpenGL frame lock comes after, and the guest keeps the last.
    let profile = started(Some(48), &[("WINE_GL_FRAME_LOCK", "75")]);
    let locks: Vec<_> = options(&profile, "--env")
        .into_iter()
        .filter(|variable| variable.starts_with("WINE_GL_FRAME_LOCK="))
        .collect();
    assert_eq!(locks, ["WINE_GL_FRAME_LOCK=48", "WINE_GL_FRAME_LOCK=75"]);
}

#[test]
fn dxmt_s_render_server_knows_the_game_s_program_and_keeps_its_shaders_per_game() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(install.join("Game")).unwrap();
    fs::write(install.join("Game/Game.exe"), pe()).unwrap();
    let target = wine::target::<Plain>(
        &linux_config(&root),
        &game(&install),
        &launch_target(&install.join("Game/Game.exe"), &[]),
        HashMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(options(&target, "--program"), ["Game.exe"]);

    let (_, server) = run_launcher(
        &root,
        &["--program", "Game.exe"],
        &[("OBELISK_APP_NAME", "My Game")],
    );
    let lines: Vec<&str> = server.lines().collect();
    assert_eq!(lines[3], "Game.exe");
    assert!(
        lines[4].starts_with('/')
            && lines[4].ends_with("/com.zagrios.obelisk.game.My-Game.dxmt/dxmt"),
        "{}",
        lines[4]
    );

    // D3DMetal's server is no DXMT, and a launch that names no program
    // leaves DXMT its own.
    for options in [
        &["--graphics", "d3dmetal", "--program", "Game.exe"][..],
        &[],
    ] {
        let (_, server) = run_launcher(&root, options, &[]);
        assert_eq!(server.lines().nth(3), Some("unset"), "{options:?}");
    }
}

#[test]
fn low_input_delay_reaches_neptune_s_swapchain_in_the_guest() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    let mut config = linux_config(&root);
    let mut started = |low_latency| {
        config.settings.low_latency = low_latency;
        wine::target::<Plain>(
            &config,
            &game(&install),
            &launch_target(&install.join("Game.exe"), &[]),
            HashMap::new(),
            None,
        )
        .unwrap()
    };

    let (on, off) = (started(true), started(false));

    assert!(options(&on, "--env").contains(&"NPT_MAX_FRAME_LATENCY=1"));
    config.settings.scroll_percent = 50;
    let slower = wine::target::<Plain>(
        &config,
        &game(&install),
        &launch_target(&install.join("Game.exe"), &[]),
        HashMap::new(),
        None,
    )
    .unwrap();
    assert!(options(&slower, "--env").contains(&"WINE_OBELISK_SCROLL_PERCENT=50"));
    assert!(
        !options(&off, "--env")
            .iter()
            .any(|variable| variable.starts_with("NPT_MAX_FRAME_LATENCY="))
    );
    assert!(
        wine::Engine::Linux
            .reserved()
            .variables
            .contains(&"NPT_MAX_FRAME_LATENCY")
    );
}

/// A Steam game whose program is `Game/start_protected_game.exe`, in a
/// runtime that carries steam-hostpid.so when `host_pid`.
fn steam_target(root: &Path, host_pid: bool) -> (wine::Config, Target) {
    let install = root.join("install");
    fs::create_dir_all(install.join("Game")).unwrap();
    let program = install.join("Game/start_protected_game.exe");
    fs::write(&program, pe()).unwrap();
    let config = linux_config(root);
    if host_pid {
        fs::create_dir_all(config.runtime.join("guest")).unwrap();
        fs::write(config.runtime.join("guest").join(HOST_PID), b"elf").unwrap();
    }
    let target = wine::target::<SteamClient>(
        &config,
        &game(&install),
        &launch_target(&program, &["-eac"]),
        HashMap::new(),
        None,
    )
    .unwrap();
    (config, target)
}

#[test]
fn a_steam_game_starts_behind_steam_exe_with_valve_s_linux_client_and_its_session_s_values() {
    let (_directory, root) = installation();
    let (config, target) = steam_target(&root, true);

    assert_eq!(
        guest_command(&target),
        [
            r"C:\windows\system32\steam.exe",
            "/opt/game/Game/start_protected_game.exe",
            "-eac"
        ]
    );
    assert_eq!(target.arguments[6], "/opt/game/Game");
    let runtime = config.runtime.display();
    assert_eq!(
        options(&target, "--bind"),
        [
            format!("/opt/steam={runtime}/steam:ro"),
            format!("/opt/obelisk={runtime}/guest:ro"),
        ]
    );
    assert!(options(&target, "--env").contains(&"LD_PRELOAD=/opt/obelisk/steam-hostpid.so"));
    // The host's ports exist only once the session starts the game.
    assert_eq!(options(&target, "--pass"), ["SteamAppId", "Steam3Master"]);
}

#[test]
fn a_runtime_without_the_host_pid_library_preloads_nothing() {
    let (_directory, root) = installation();
    let (config, target) = steam_target(&root, false);

    assert_eq!(
        options(&target, "--bind"),
        [format!("/opt/steam={}/steam:ro", config.runtime.display())]
    );
    assert!(
        !options(&target, "--env")
            .iter()
            .any(|variable| variable.starts_with("LD_PRELOAD="))
    );
}

#[test]
fn the_guest_home_leads_lsteamclient_to_the_runtime_s_linux_steamclient() {
    let (_directory, root) = installation();
    let config = linux_config(&root);
    let link = home(&config.prefix).unwrap().join(".steam/sdk64");

    link_steam_client(&config).unwrap();
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("/opt/steam/linux64")
    );
    link_steam_client(&config).unwrap();
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("/opt/steam/linux64")
    );

    // A link elsewhere is replaced; anything else is never removed.
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/elsewhere", &link).unwrap();
    link_steam_client(&config).unwrap();
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new("/opt/steam/linux64")
    );
    fs::remove_file(&link).unwrap();
    fs::create_dir(&link).unwrap();
    assert!(matches!(link_steam_client(&config), Err(Error::Storage)));
    assert!(link.is_dir());
}

/// The servers record their arguments in `wsd.txt` and `server.txt` before
/// listening. The engine checks the render socket in the guest's bind and
/// records what it was asked to run in `engine.txt`.
fn recording_runtime(root: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let runtime = root.join("runtime");
    let script = |relative: &str, body: &str| {
        let path = runtime.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(
        "engine/wsd",
        r#"printf '%s\n' "$@" > "$OBELISK_TEST_ROOT/wsd.txt"
exec /usr/bin/nc -lU "$2/wsd.sock""#,
    );
    let server = r#"printf '%s\n' "$NPT_BACKEND $NPT_D3D12_LIBRARY_PATH" "$RENDER_SERVER_EXEC_PATH" \
    "residency set ${DMN_RESIDENCY_SET-default}" "${DXMT_APP_NAME-unset}" "${DXMT_SHADER_CACHE_PATH-unset}" \
    "$@" > "$OBELISK_TEST_ROOT/server.txt"
while [ "$#" -gt 1 ]; do
    [ "$1" = --socket-path ] && exec /usr/bin/nc -lU "$2"
    shift
done
exit 2"#;
    script("graphics/bin/virgl_test_server", server);
    script("graphics/x86_64/bin/virgl_test_server", server);
    script(
        "graphics/libexec/virgl_render_server",
        r#"echo "arm64 $*" >> "$OBELISK_TEST_ROOT/servers.txt""#,
    );
    script(
        "graphics/x86_64/libexec/virgl_render_server",
        r#"echo "Intel $*" >> "$OBELISK_TEST_ROOT/servers.txt""#,
    );
    script(
        "engine/fexdarwin-run",
        r#"sockets=${FEXDARWIN_BIND#*;/run/obelisk=}
[ -S "${sockets%%;*}/vtest.sock" ] || exit 1
{ printf '%s\n' "$FEXDARWIN_BIND" "files $(ulimit -S -n)"; printf '%s\n' "$@"; } > "$OBELISK_TEST_ROOT/engine.txt""#,
    );
    runtime
}

/// Runs the launcher with `options` and the program `Game.exe`, from an
/// environment with `variables` and the Finder's 256 open files.
fn run_launcher(root: &Path, options: &[&str], variables: &[(&str, &str)]) -> (String, String) {
    run_launcher_of(&recording_runtime(root), root, options, variables);
    (
        fs::read_to_string(root.join("engine.txt")).unwrap(),
        fs::read_to_string(root.join("server.txt")).unwrap(),
    )
}

/// Runs the launcher of `runtime` so, to its end.
fn run_launcher_of(runtime: &Path, root: &Path, options: &[&str], variables: &[(&str, &str)]) {
    let mut command = Command::new("/bin/bash");
    command
        .arg("-c")
        .arg(r#"ulimit -S -n 256; exec /bin/bash -c "$0" "$@""#)
        .arg(LAUNCHER)
        .arg("obelisk-linux-engine")
        .arg(runtime)
        .arg(root.join("home"))
        .arg(root.join("install"))
        .arg("/opt/game")
        .args(options)
        .args(["--", "/opt/game/Game.exe", "-flag"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", root)
        .env("OBELISK_TEST_ROOT", root)
        .envs(variables.iter().copied());
    let status = command.stdin(Stdio::null()).status().unwrap();
    assert!(status.success(), "{status:?}");
}

#[test]
fn the_launcher_hands_the_guest_its_binds_its_variables_and_the_session_s_values() {
    let (_directory, root) = installation();
    let runtime = root.join("runtime");

    let (engine, server) = run_launcher(
        &root,
        &[
            "--graphics",
            "dxmt",
            "--bind",
            "/opt/steam=/runtime/steam:ro",
            "--env",
            "WINEPREFIX=/home/user/prefix",
            "--pass",
            "Steam3Master",
            "--pass",
            "SteamClientService",
        ],
        &[("Steam3Master", "127.0.0.1:5000")],
    );

    let lines: Vec<&str> = engine.lines().collect();
    assert!(
        lines[0].starts_with(&format!(
            "/opt/wine={}/wine:ro;/home/user={};/opt/game={};/run/obelisk=",
            runtime.display(),
            root.join("home").display(),
            root.join("install").display()
        )),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].ends_with(";/opt/steam=/runtime/steam:ro"),
        "{}",
        lines[0]
    );
    // The Finder's 256 files are not enough for Wine.
    let files: u64 = lines[1].strip_prefix("files ").unwrap().parse().unwrap();
    assert!(files >= 10240, "{files}");
    let variables: Vec<&str> = lines
        .windows(2)
        .filter(|pair| pair[0] == "--env" && !pair[1].starts_with("TZ="))
        .map(|pair| pair[1])
        .collect();
    assert_eq!(
        variables,
        [
            "WINEPREFIX=/home/user/prefix",
            "Steam3Master=127.0.0.1:5000"
        ]
    );
    assert!(lines.ends_with(&["sh", "/opt/game/Game.exe", "-flag"]));
    let dxmt = runtime.join("graphics/dxmt-native.framework/Versions/A/dxmt-native");
    assert_eq!(
        server.lines().next().unwrap(),
        format!("dxmt {}", dxmt.display())
    );
    assert_eq!(server.lines().nth(2).unwrap(), "residency set default");
}

#[test]
fn the_launcher_starts_the_window_server_with_the_render_resolution_and_frame_rate_it_was_given() {
    for options in [
        &[][..],
        &["--render-percent", "50"],
        &["--render-percent", "50", "--frame-rate", "60"],
    ] {
        let (_directory, root) = installation();

        let (engine, _) = run_launcher(&root, options, &[]);

        // Its folder is the launcher's own, named after its pid.
        let recorded = fs::read_to_string(root.join("wsd.txt")).unwrap();
        let lines: Vec<&str> = recorded.lines().collect();
        assert_eq!(lines[0], "--dir", "{options:?}");
        assert!(lines[1].starts_with("obelisk-engine-"), "{options:?}");
        assert_eq!(lines[2..], *options, "{options:?}");
        // The render resolution and the frame rate are the window server's
        // alone: the guest and its Wine never see them.
        assert!(!engine.contains("--render-percent"), "{engine}");
        assert!(!engine.contains("--frame-rate"), "{engine}");
    }
}

#[test]
fn a_window_server_that_asks_the_launcher_to_end_while_it_ends_keeps_the_game_s_exit_status() {
    use std::os::unix::fs::PermissionsExt;
    let (_directory, root) = installation();
    let runtime = recording_runtime(&root);
    // wsd stopped with a window still open asks its parent, the launcher, to
    // end the game.
    let wsd = runtime.join("engine/wsd");
    fs::write(
        &wsd,
        r#"#!/bin/sh
trap 'kill -TERM $PPID; kill $listener; exit 0' TERM
/usr/bin/nc -lU "$2/wsd.sock" &
listener=$!
wait $listener
"#,
    )
    .unwrap();
    fs::set_permissions(&wsd, fs::Permissions::from_mode(0o755)).unwrap();

    run_launcher_of(&runtime, &root, &[], &[]);
}

#[test]
fn the_launcher_s_game_bundle_is_a_game_that_says_when_game_mode_is_kept_off() {
    for (options, off) in [(&[][..], false), (&["--game-mode", "off"], true)] {
        let (_directory, root) = installation();

        run_launcher(&root, options, &[("OBELISK_APP_NAME", "My Game")]);

        let bundle = root.join("obelisk-apps/My-Game/My Game.app");
        let plist = fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("public.app-category.games"), "{plist}");
        assert_eq!(
            plist.contains("<key>LSSupportsGameMode</key><false/>"),
            off,
            "{plist}"
        );
    }
}

#[test]
fn the_guest_gets_the_mac_s_time_zone_unless_the_caller_passes_one() {
    // The guest root has no zone file: without TZ, every program ran in UTC.
    let mac = fs::read("/etc/localtime").ok().and_then(|zone| {
        let text = String::from_utf8_lossy(&zone).into_owned();
        let rule: String = text
            .trim_end()
            .rsplit('\n')
            .next()?
            .chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .collect();
        (!rule.is_empty()).then(|| format!("TZ={rule}"))
    });
    for (options, expected) in [
        (&[][..], mac.clone()),
        (&["--env", "TZ=UTC0"][..], Some("TZ=UTC0".to_owned())),
    ] {
        let (_directory, root) = installation();

        let (engine, _) = run_launcher(&root, options, &[]);

        let lines: Vec<&str> = engine.lines().collect();
        let zones: Vec<&str> = lines
            .windows(2)
            .filter(|pair| pair[0] == "--env" && pair[1].starts_with("TZ="))
            .map(|pair| pair[1])
            .collect();
        assert_eq!(
            zones,
            expected.iter().map(String::as_str).collect::<Vec<_>>()
        );
    }
}

#[test]
fn the_launcher_hands_the_guest_none_of_the_locale_in_its_own_environment() {
    let (_directory, root) = installation();

    let (engine, _) = run_launcher(
        &root,
        &["--env", "LC_ALL=it_IT.UTF-8"],
        &[
            ("LANG", "fr_FR.UTF-8"),
            ("LC_ALL", "de_DE.UTF-8"),
            ("LC_CTYPE", "de_DE.UTF-8"),
        ],
    );

    // Only the variables the caller names reach the guest: the locale of the
    // launcher's own process, which the game's environment holds, does not.
    let lines: Vec<&str> = engine.lines().collect();
    let variables: Vec<&str> = lines
        .windows(2)
        .filter(|pair| pair[0] == "--env" && !pair[1].starts_with("TZ="))
        .map(|pair| pair[1])
        .collect();
    assert_eq!(variables, ["LC_ALL=it_IT.UTF-8"]);
}

#[test]
fn the_guest_speaks_the_locale_its_launch_settings_carry_and_no_other() {
    let (_directory, root) = installation();
    let environment = |locale: Option<&str>| {
        let mut config = linux_config(&root);
        config.settings.locale = locale.map(str::to_owned);
        config.settings.variables =
            std::collections::BTreeMap::from([("ZZ_PROFILE".to_owned(), "1".to_owned())]);
        guest_environment(&config)
    };
    let names = |environment: &[(String, String)]| -> Vec<String> {
        environment.iter().map(|(name, _)| name.clone()).collect()
    };

    // A locale no runner has, so no process environment can stand in for it.
    let with = environment(Some("tl_PH"));

    assert!(with.contains(&("LC_ALL".into(), "tl_PH.UTF-8".into())));
    assert!(
        with.contains(&("LANG".into(), "en_US.UTF-8".into())),
        "Wine takes nothing from LANG"
    );
    // The chain: the engine's own variables, then the locale, then the
    // profile's.
    assert_eq!(
        names(&with)[names(&with).len() - 2..],
        ["LC_ALL", "ZZ_PROFILE"]
    );
    assert!(
        !names(&environment(None))
            .iter()
            .any(|name| name == "LC_ALL")
    );
}

#[test]
fn the_launcher_enables_multiple_render_clients_on_both_backends() {
    for backend in ["dxmt", "d3dmetal"] {
        let (_directory, root) = installation();
        let (_, server) = run_launcher(&root, &["--graphics", backend], &[]);

        assert!(
            server.lines().any(|arg| arg == "--multi-clients"),
            "{backend}: {server}"
        );
    }
}

#[test]
fn the_launcher_runs_d3dmetal_in_the_intel_render_server() {
    let (_directory, root) = installation();

    let (_, server) = run_launcher(&root, &["--graphics", "d3dmetal"], &[]);

    let library = root.join("runtime/graphics/x86_64/lib/libd3dmetal-native.dylib");
    assert_eq!(
        server.lines().next().unwrap(),
        format!("d3dmetal {}", library.display())
    );
    // Buffers are resident per command buffer, not pinned in a residency set.
    assert_eq!(server.lines().nth(2).unwrap(), "residency set 0");
}

#[test]
fn each_backend_s_render_server_runs_from_its_own_bundle_inside_the_game_s() {
    use std::os::unix::fs::MetadataExt;
    // Metal keeps compiled shaders per bundle identifier: a server outside any
    // bundle shared one cache with every other, which DXMT's emptied.
    for (backend, source, translated) in [
        ("dxmt", "graphics/libexec/virgl_render_server", ""),
        (
            "d3dmetal",
            "graphics/x86_64/libexec/virgl_render_server",
            "Intel --obelisk-translate\nIntel --obelisk-translate\n",
        ),
    ] {
        let (_directory, root) = installation();
        let helper = root.join(format!(
            "obelisk-apps/My-Game/My Game.app/Contents/Helpers/{backend}.app"
        ));
        let executable = helper.join("Contents/MacOS/virgl_render_server");
        let mut copies = Vec::new();

        for _ in 0..2 {
            let (_, server) = run_launcher(
                &root,
                &["--graphics", backend],
                &[("OBELISK_APP_NAME", "My Game")],
            );
            assert_eq!(server.lines().nth(1).unwrap(), executable.to_str().unwrap());
            copies.push(fs::metadata(&executable).unwrap().ino());
        }

        assert_eq!(
            fs::read(&executable).unwrap(),
            fs::read(root.join("runtime").join(source)).unwrap()
        );
        // The copy stays from one launch to the next, with its Rosetta
        // translation, and the Intel one is translated before the game.
        assert_eq!(copies[0], copies[1]);
        let runs = fs::read_to_string(root.join("servers.txt")).unwrap_or_default();
        assert_eq!(runs, translated);
        let plist = fs::read_to_string(helper.join("Contents/Info.plist")).unwrap();
        assert!(
            plist.contains(&format!(
                "<string>com.zagrios.obelisk.game.My-Game.{backend}</string>"
            )),
            "{plist}"
        );
    }
}

#[test]
fn the_launcher_refuses_an_option_it_does_not_know_or_a_variable_name_that_is_not_one() {
    let (_directory, root) = installation();
    let runtime = recording_runtime(&root);
    for options in [&["--other", "x"][..], &["--pass", "A;B"], &["--env"]] {
        let status = Command::new("/bin/bash")
            .arg("-c")
            .arg(LAUNCHER)
            .arg("obelisk-linux-engine")
            .arg(&runtime)
            .arg(root.join("home"))
            .arg(root.join("install"))
            .arg("/opt/game")
            .args(options)
            .args(["--", "/opt/game/Game.exe"])
            .env_clear()
            .env("TMPDIR", &root)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2), "{options:?}");
    }
    assert!(!root.join("engine.txt").exists());
}

/// A release whose Intel render servers and Obelisk's Intel helper only
/// record that they ran, into `calls`; the helper succeeds unless `failing`.
fn translating_release(root: &Path, failing: bool) -> (wine::Config, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let config = linux_config(root);
    let config = wine::Config {
        runtime: root.join("release/linux"),
        settings: Settings {
            graphics: wine::Graphics::D3DMetal,
            ..config.settings.clone()
        },
        ..config
    };
    let helpers = root.join("Helpers");
    let calls = root.join("calls");
    let script = |path: PathBuf, body: String| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let record = format!(r#"echo "$(basename "$0") $*" >> "{}""#, calls.display());
    let server = config.runtime.join("graphics/x86_64");
    script(server.join("bin/virgl_test_server"), record.clone());
    script(server.join("libexec/virgl_render_server"), record.clone());
    let exit = if failing { "exit 1" } else { "exit 0" };
    script(
        helpers.join(crate::package::SDK_INTEL),
        format!("{record}\n{exit}"),
    );
    (config, calls)
}

#[test]
fn d3dmetal_is_translated_once_per_runtime_and_macos_build_before_its_first_game() {
    let (_directory, root) = installation();
    let (config, calls) = translating_release(&root, false);
    let helpers = root.join("Helpers");

    translate_d3dmetal(&config, &helpers);

    let server = config.runtime.join("graphics/x86_64");
    assert_eq!(
        fs::read_to_string(&calls)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            "virgl_test_server --obelisk-translate".to_owned(),
            "virgl_render_server --obelisk-translate".to_owned(),
            format!(
                "{} warm-d3dmetal {} {}",
                crate::package::SDK_INTEL,
                server.join("lib/libd3dmetal-native.dylib").display(),
                root.join("release/lib/external/D3DMetal.framework")
                    .display()
            ),
        ]
    );
    let record = config.runtime.join(TRANSLATED);
    assert_eq!(fs::read_to_string(&record).ok(), macos_build());

    fs::remove_file(&calls).unwrap();
    translate_d3dmetal(&config, &helpers);
    assert!(!calls.exists(), "already translated");

    // A macOS update drops Rosetta's translations.
    fs::write(&record, "an older build").unwrap();
    translate_d3dmetal(&config, &helpers);
    assert_eq!(fs::read_to_string(&calls).unwrap().lines().count(), 3);
}

#[test]
fn a_failed_translation_is_tried_again_and_a_dxmt_game_needs_none() {
    let (_directory, root) = installation();
    let (config, calls) = translating_release(&root, true);
    let helpers = root.join("Helpers");

    translate_d3dmetal(&config, &helpers);
    assert!(!config.runtime.join(TRANSLATED).exists());
    translate_d3dmetal(&config, &helpers);
    assert_eq!(fs::read_to_string(&calls).unwrap().lines().count(), 6);

    fs::remove_file(&calls).unwrap();
    let dxmt = wine::Config {
        settings: Settings {
            graphics: wine::Graphics::Dxmt,
            ..config.settings.clone()
        },
        ..config
    };
    translate_d3dmetal(&dxmt, &helpers);
    assert!(!calls.exists());
}

/// macOS itself follows the switch from one launch of a game to the next,
/// which it did not while the launcher only rewrote the bundle's Info.plist.
/// The window server here is an app that goes full screen, and the engine
/// asks `gamepolicyctl`, which Xcode ships, whether Game Mode is on. It takes
/// the screen for a few seconds at each launch.
#[test]
#[ignore]
fn macos_follows_game_mode_from_one_launch_to_the_next() {
    use std::os::unix::fs::PermissionsExt;
    let (_directory, root) = installation();
    let runtime = recording_runtime(&root);
    let source = root.join("wsd.swift");
    fs::write(
        &source,
        r#"import AppKit
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 600),
                      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
window.collectionBehavior = [.fullScreenPrimary]
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
DispatchQueue.main.asyncAfter(deadline: .now() + 1) { window.toggleFullScreen(nil) }
app.run()
"#,
    )
    .unwrap();
    let wsd = runtime.join("engine/wsd");
    let built = Command::new("/usr/bin/xcrun")
        .args(["swiftc", "-O", "-o"])
        .args([&wsd, &source])
        .status()
        .unwrap();
    assert!(built.success(), "{built:?}");
    // This window server listens on no socket: the launcher waits its five
    // seconds for one, by when the window is full screen.
    let engine = runtime.join("engine/fexdarwin-run");
    fs::write(
        &engine,
        "#!/bin/sh\nsleep 2\n/usr/bin/xcrun gamepolicyctl game-mode status > \"$OBELISK_TEST_ROOT/game-mode.txt\"\n",
    )
    .unwrap();
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();

    for (options, on) in [
        (&[][..], true),
        (&["--game-mode", "off"], false),
        (&[], true),
    ] {
        run_launcher_of(&runtime, &root, options, &[("OBELISK_APP_NAME", "My Game")]);

        let status = fs::read_to_string(root.join("game-mode.txt")).unwrap();
        let first = status.lines().next().unwrap_or_default();
        assert_eq!(first.contains("on"), on, "{options:?}: {status}");
    }
}

/// End to end on an installed engine runtime, through `prepare` and the
/// launcher as a launch runs them: `OBELISK_LINUX_ENGINE_RUNTIME` names the
/// runtime, `OBELISK_LINUX_ENGINE_PROGRAM` a Windows program that exits by
/// itself, `OBELISK_LINUX_ENGINE_ARGUMENTS` its arguments, and
/// `OBELISK_LINUX_ENGINE_GRAPHICS=d3dmetal` its renderer. It opens a window.
#[test]
#[ignore]
fn smoke() {
    let runtime = PathBuf::from(std::env::var("OBELISK_LINUX_ENGINE_RUNTIME").unwrap());
    let program = PathBuf::from(std::env::var("OBELISK_LINUX_ENGINE_PROGRAM").unwrap());
    let arguments = std::env::var("OBELISK_LINUX_ENGINE_ARGUMENTS").unwrap_or_default();
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    let executable = install.join(program.file_name().unwrap());
    fs::copy(&program, &executable).unwrap();
    let config = wine::Config {
        runtime,
        prefix: root.join("Prefixes/game-linux/prefix"),
        log: root.join("logs/game.log"),
        settings: Settings {
            engine: wine::Engine::Linux,
            graphics: match std::env::var("OBELISK_LINUX_ENGINE_GRAPHICS").as_deref() {
                Ok("d3dmetal") => wine::Graphics::D3DMetal,
                _ => wine::Graphics::Dxmt,
            },
            ..Settings::default()
        },
    };
    let arguments: Vec<&str> = arguments.split_whitespace().collect();
    let launch = launch_target(&executable, &arguments);

    let locations = crate::wine::tests::locations(&root);
    wine::prepare(&config, &locations, &install, &launch, &Plain).unwrap();
    let target =
        wine::target::<Plain>(&config, &game(&install), &launch, HashMap::new(), None).unwrap();
    let output = Command::new(&target.executable)
        .args(&target.arguments)
        .current_dir(&target.working_directory)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    let errors = String::from_utf8_lossy(&output.stderr);
    println!(
        "{}",
        errors
            .lines()
            .rev()
            .take(15)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(output.status.success(), "{:?}", output.status);
}

#[test]
fn optional_d3d9_and_d3d10core_are_furnished_and_enabled_when_present() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();
    let executable = install.join("Game.exe");
    fs::write(&executable, pe()).unwrap();
    let config = linux_config(&root);
    let launched = launch_target(&executable, &[]);

    libraries::furnish_optional_direct3d(&config).unwrap();
    let target_without =
        wine::target::<Plain>(&config, &game(&install), &launched, HashMap::new(), None).unwrap();
    let ov_without = options(&target_without, "--env")
        .into_iter()
        .find_map(|entry| entry.strip_prefix("WINEDLLOVERRIDES=").map(str::to_owned))
        .unwrap();
    assert_eq!(
        ov_without,
        "mscoree,mshtml=;winemenubuilder.exe=d;d3d11,dxgi,d3d12=n"
    );

    fs::create_dir_all(&config.prefix).unwrap();
    let win_dir = config.runtime.join("windows");
    fs::create_dir_all(&win_dir).unwrap();
    fs::write(win_dir.join("d3d9.dll"), pe()).unwrap();
    fs::write(win_dir.join("d3d10core.dll"), pe()).unwrap();

    libraries::furnish_optional_direct3d(&config).unwrap();
    let sys32 = config.prefix.join("drive_c/windows/system32");
    assert!(sys32.join("d3d9.dll").is_file());
    assert!(sys32.join("d3d10core.dll").is_file());

    let target_with =
        wine::target::<Plain>(&config, &game(&install), &launched, HashMap::new(), None).unwrap();
    let ov_with = options(&target_with, "--env")
        .into_iter()
        .find_map(|entry| entry.strip_prefix("WINEDLLOVERRIDES=").map(str::to_owned))
        .unwrap();
    assert_eq!(
        ov_with,
        "mscoree,mshtml=;winemenubuilder.exe=d;d3d11,dxgi,d3d12,d3d9,d3d10core=n"
    );
}

#[test]
fn wow64_32bit_libraries_are_furnished_into_syswow64_when_present() {
    let (_directory, root) = installation();
    let config = linux_config(&root);
    fs::create_dir_all(&config.prefix).unwrap();

    let pe32 = crate::pe::tests::Fixture {
        machine: crate::pe::tests::I386,
        ..crate::pe::tests::Fixture::default()
    }
    .bytes();

    libraries::furnish_wow64(&config).unwrap();
    let syswow64 = config.prefix.join("drive_c/windows/syswow64");
    assert!(!syswow64.exists());

    let win32 = config.runtime.join("windows/i386");
    let wine32 = config.runtime.join("wine/lib/wine/i386-windows");
    fs::create_dir_all(&win32).unwrap();
    fs::create_dir_all(&wine32).unwrap();
    for dll in ["d3d11.dll", "dxgi.dll", "d3d12.dll", "d3d9.dll", "d3d10core.dll"] {
        fs::write(win32.join(dll), &pe32).unwrap();
    }
    for dll in ["nptunix.dll", "advapi32.dll", "cryptbase.dll"] {
        fs::write(wine32.join(dll), &pe32).unwrap();
    }

    libraries::furnish_wow64(&config).unwrap();
    for dll in [
        "d3d11.dll",
        "dxgi.dll",
        "d3d12.dll",
        "d3d9.dll",
        "d3d10core.dll",
        "nptunix.dll",
        "advapi32.dll",
        "cryptbase.dll",
    ] {
        assert!(syswow64.join(dll).is_file(), "missing syswow64/{dll}");
    }
}

#[test]
fn x87_reduced_precision_is_enabled_only_for_32_bit_games() {
    let (_directory, root) = installation();
    let install = root.join("install");
    fs::create_dir_all(&install).unwrap();

    let pe32 = crate::pe::tests::Fixture {
        machine: crate::pe::tests::I386,
        ..crate::pe::tests::Fixture::default()
    }
    .bytes();
    let exe32 = install.join("Game32.exe");
    let exe64 = install.join("Game64.exe");
    fs::write(&exe32, &pe32).unwrap();
    fs::write(&exe64, pe()).unwrap();

    let config = linux_config(&root);
    let target32 = wine::target::<Plain>(
        &config,
        &game(&install),
        &launch_target(&exe32, &[]),
        HashMap::new(),
        None,
    )
    .unwrap();
    let target64 = wine::target::<Plain>(
        &config,
        &game(&install),
        &launch_target(&exe64, &[]),
        HashMap::new(),
        None,
    )
    .unwrap();

    assert_eq!(options(&target32, "--x87-reduced-precision"), ["on"]);
    assert!(options(&target64, "--x87-reduced-precision").is_empty());

    let (args, _) = run_launcher(&root, &["--x87-reduced-precision", "on"], &[]);
    assert!(
        args.contains("--fex-config\nX87REDUCEDPRECISION=1\n"),
        "expected --fex-config X87REDUCEDPRECISION=1 in fexdarwin-run args: {args}"
    );
    let (args_off, _) = run_launcher(&root, &[], &[]);
    assert!(
        !args_off.contains("X87REDUCEDPRECISION"),
        "unexpected X87REDUCEDPRECISION when flag is omitted: {args_off}"
    );
}
