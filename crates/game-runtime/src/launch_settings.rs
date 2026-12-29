//! Launch settings: how one Windows installation runs, its game's profile
//! with the player's choices over it, in the player's language. The player
//! picks the arguments added to its command line, its engine, then the CPU
//! translator that engine has, then the graphics backend that renders its
//! Direct3D there and that backend's options, each offered as the engine
//! allows, the render resolution on the engines that offer one, Metal's
//! Performance HUD over the game, whether macOS's Game Mode comes on for it,
//! on the engines that can keep it off, and the environment variables and
//! DLL overrides its Wine gets over its profile's. Only what differs from the
//! profile is kept, one file per installation in Obelisk's library, named
//! as its Wine prefix is. It goes when the
//! installation is uninstalled, and a change applies from the game's next
//! launch.
//!
//! The render resolution is the share of the screen's pixels, per axis and in
//! whole percent, that the game sees and renders at: the engine's window
//! server applies it for the whole session, and macOS scales the picture up.
//! It is no profile field, since a build that reads the profile table from
//! `main` refuses an entry with a field it does not know. A Voile release that
//! predates `--render-percent` ignores it.
//!
//! A frame cap holds the game to the screen's refresh rate over a whole
//! number of refreshes, which Obelisk tells the launch settings as the
//! screens change, so that each frame shows for about as many refreshes.
use crate::{
    profile::{self, Profile},
    wine::{Engine, Graphics, GraphicsOptions, Install},
};
use obelisk_core::launch::LaunchTarget;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// How one Windows installation runs from its next launch: its game's
/// profile with its player's choices over it, in its player's language. It
/// travels whole to the Game session, so nothing there looks the profile, or
/// the player's language, up again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub engine: Engine,
    /// What renders its Direct3D on that engine; always one `engine` offers.
    pub graphics: Graphics,
    /// What it asks of that backend.
    pub options: GraphicsOptions,
    /// Wine's own Direct3D renders it instead, through OpenGL; only on an
    /// engine that offers it.
    #[serde(default)]
    pub compatibility: bool,
    /// The program its profile starts instead of its publisher's, relative
    /// to the installation.
    pub executable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) replace_only: Option<PathBuf>,
    /// Its installation's Easy Anti-Cheat bootstrapper, relative to it, which
    /// starts instead of a publisher's program the engine cannot run.
    pub bootstrapper: Option<String>,
    /// What its profile adds to the storefront's arguments, then the
    /// player's language for a game that reads it from its command line.
    pub profile_arguments: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) arguments_unless: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) hide_avx: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) processes: Option<profile::Processes>,
    /// What its player adds after those, split as typed. The game's log
    /// shows only these.
    pub arguments: Vec<String>,
    /// The environment variables every Wine command of its prefix runs
    /// with, over Obelisk's own.
    pub variables: BTreeMap<String, String>,
    /// How Wine loads some of its DLLs, as `WINEDLLOVERRIDES` spells them.
    pub dll_overrides: BTreeMap<String, String>,
    /// Metal's Performance HUD shows over the game.
    pub performance_hud: bool,
    /// The share of the screen's pixels the game renders at; always one `engine` offers.
    #[serde(default = "full_render_percent")]
    pub render_percent: u32,
    /// MetalFX Spatial upscales the game's picture on its way to the screen;
    /// true only where its backend offers it.
    #[serde(default)]
    pub metalfx_spatial: bool,
    /// The game queues at most one frame ahead of the screen, for less input
    /// delay; true only where its backend offers it.
    #[serde(default)]
    pub low_latency: bool,
    /// Wine lists the common display modes a screen lacks, and macOS scales
    /// a full-screen game at one of them to the screen.
    #[serde(default)]
    pub emulate_modes: bool,
    /// How far a mouse wheel's notch scrolls, in whole percent of Wine's own.
    #[serde(default = "normal_scroll_percent")]
    pub scroll_percent: u16,
    /// macOS may turn its Game Mode on for the game; false only on an engine
    /// that can keep it off.
    #[serde(default = "game_mode")]
    pub game_mode: bool,
    /// The most frames a second it shows, the screen's refresh rate over a
    /// whole number of refreshes; None when uncapped.
    #[serde(default)]
    pub frame_cap: Option<u32>,
    /// The player's locale, such as `it_IT`, as `of` and `choose` were given
    /// it. The Linux engine's guest takes its Windows locale from it: the
    /// supervisor that builds an Epic or GOG target has no environment of
    /// Obelisk's to read it from. Rosetta's Wine takes its locale from the
    /// game's environment instead.
    #[serde(default)]
    pub locale: Option<String>,
}

/// How a game no profile names runs without choices: in Rosetta's Wine,
/// with D3DMetal.
#[cfg(test)]
impl Default for Settings {
    fn default() -> Self {
        Choices::default().apply(&Profile::default())
    }
}

/// Filter the profile and player settings separately. Storefront arguments
/// belong to the launch target and must never reach this function.
fn rating_arguments(arguments: &[String]) -> Vec<String> {
    // Keep in sync with readArguments on the website. Match anywhere in a
    // token so that -flag=value and quoted options are covered too.
    static PRIVATE_ARGUMENT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)auth|pass|token|secret|login|user|account|session|cookie|",
            r"connect|server|address|email|ticket|epic|steam[-_]?id|credential|proxy|host|",
            r"key(?:file|chain|id|value|$|[-_=:\s])|",
            r"bearer|private|nickname|(?:^|[-+\s])(?:ip(?:addr)?|name|pwd)(?:$|[=:\s])|",
            r"[@/\\\p{Cc}]|(?:[0-9]{1,3}\.){3}[0-9]{1,3}|::|(?:[0-9a-f]{1,4}:){2}|",
            r"[0-9]{12,}|[0-9a-f]{8}-[0-9a-f]{4}-|[a-z0-9_]{32,}",
        ))
        .expect("valid rating argument blacklist")
    });

    let mut result = Vec::new();
    let mut skip_value = false;
    // Remove the entire option with its values, including multi-word values.
    for group in arguments.chunk_by(|_, next| !next.starts_with(['-', '+'])) {
        let private = group.iter().any(|arg| PRIVATE_ARGUMENT.is_match(arg));
        if !private && !skip_value {
            result.extend_from_slice(group);
        }
        // A standalone credential flag can have a value starting with '-'.
        skip_value = private && group.len() == 1 && !group[0].contains(['=', ':', ' ']);
    }
    result
}

impl Settings {
    pub(crate) fn rating_profile_arguments(&self) -> Vec<String> {
        let mut arguments = rating_arguments(&self.profile_arguments);
        // Rocket League's automatic language switch comes from the Mac's locale.
        arguments.retain(|arg| !arg.starts_with("-language="));
        arguments
    }

    pub(crate) fn rating_custom_arguments(&self) -> Vec<String> {
        rating_arguments(&self.arguments)
    }

    /// Keep the raw command line out of the session. Filtered arguments travel separately.
    pub(crate) fn rating_options(&self) -> Choices {
        Choices {
            arguments: None,
            engine: Some(self.engine),
            graphics: Some(self.graphics),
            ray_tracing: Some(self.options.ray_tracing),
            compatibility: self.compatibility,
            dlss_on_metalfx: None,
            render_percent: Some(self.render_percent),
            metalfx_spatial: self.metalfx_spatial,
            low_latency: self.low_latency,
            emulate_modes: self.emulate_modes,
            scroll_percent: Some(self.scroll_percent),
            performance_hud: self.performance_hud,
            game_mode: Some(self.game_mode),
            frame_cap: self.frame_cap,
            // Free text, as the command line is: it stays on this Mac.
            variables: BTreeMap::new(),
            dll_overrides: BTreeMap::new(),
        }
    }

    /// Whether its backend takes `option` on its engine; none does in
    /// compatibility mode.
    pub(crate) fn takes(&self, option: GraphicsOption) -> bool {
        !self.compatibility
            && offer(self.engine)
                .graphics(self.graphics)
                .is_some_and(|offer| offer.options.contains(&option))
    }

    /// Resolve defaults for the session without retaining storefront arguments.
    /// The report and the game receive the same group of profile switches.
    pub(crate) fn prepare(&mut self, install: &Path, target: &LaunchTarget) -> LaunchTarget {
        let defaults = self.defaults_for(target);
        let prepared = self.launch(install, target, defaults);
        if defaults.is_empty() {
            self.profile_arguments.clear();
        }
        prepared
    }

    /// A storefront can issue a fresh target after preparation.
    pub(crate) fn started(&self, install: &Path, target: &LaunchTarget) -> LaunchTarget {
        self.launch(install, target, self.defaults_for(target))
    }

    fn defaults_for(&self, target: &LaunchTarget) -> &[String] {
        for switch in &self.arguments_unless {
            if target.arguments.iter().chain(&self.arguments).any(|arg| {
                let key = arg.split_once('=').map_or(arg.as_str(), |(key, _)| key);
                key.eq_ignore_ascii_case(switch)
            }) {
                return &[];
            }
        }
        &self.profile_arguments
    }

    fn replacement(&self, install: &Path, original: &Path) -> Option<&Path> {
        let alternative = Path::new(self.executable.as_ref()?);
        if let Some(expected) = &self.replace_only {
            let root = install.canonicalize().ok()?;
            if root.join(expected) != original
                || !crate::pe::Program::installed(&root, alternative)?
                    .machine()
                    .runs_in_wine()
            {
                return None;
            }
        }
        Some(alternative)
    }

    fn launch(&self, install: &Path, target: &LaunchTarget, defaults: &[String]) -> LaunchTarget {
        let original = Path::new(&target.executable);
        let instead = self.replacement(install, original).or_else(|| {
            self.bootstrapper
                .as_deref()
                .map(Path::new)
                .filter(|_| !self.engine.runs(original))
        });
        let mut started = match instead {
            None => target.clone(),
            Some(executable) => {
                let executable = install.join(executable);
                LaunchTarget {
                    working_directory: executable
                        .parent()
                        .unwrap_or(install)
                        .to_string_lossy()
                        .into_owned(),
                    executable: executable.to_string_lossy().into_owned(),
                    arguments: target.arguments.clone(),
                    is_application_bundle: false,
                }
            }
        };
        started.arguments.extend_from_slice(defaults);
        started.arguments.extend_from_slice(&self.arguments);
        started
    }
}

/// All of the screen's pixels, which a game renders at without a choice.
pub const FULL_RENDER_PERCENT: u32 = 100;

/// How far a notch scrolls without a choice, as in Wine itself.
pub const NORMAL_SCROLL_PERCENT: u16 = 100;

/// The scroll speeds a player may choose, in whole percent.
const SCROLL_PERCENTS: std::ops::RangeInclusive<u16> = 25..=400;

/// The serde default of `Settings::scroll_percent`.
fn normal_scroll_percent() -> u16 {
    NORMAL_SCROLL_PERCENT
}

/// The serde default of `Settings::render_percent`, which a handoff that
/// predates it lacks: a derived default would be 0.
fn full_render_percent() -> u32 {
    FULL_RENDER_PERCENT
}

/// The frame cap that follows the screen's refresh rate.
pub const DISPLAY_FRAME_CAP: u32 = 0;

/// The refresh rate of the Mac's main screen in hertz, 0 while unknown.
static DISPLAY_RATE: AtomicU32 = AtomicU32::new(0);

/// Keeps the refresh rate of the Mac's main screen, in hertz, which the frame
/// caps of the games launched from now on divide.
pub fn set_display_rate(hertz: u32) {
    DISPLAY_RATE.store(hertz, Ordering::Relaxed);
}

/// The refresh rate of the Mac's main screen, once Obelisk told it.
pub(crate) fn display_rate() -> Option<u32> {
    Some(DISPLAY_RATE.load(Ordering::Relaxed)).filter(|&hertz| hertz > 0)
}

/// The rate a frame `cap` holds a game to on a screen refreshing at
/// `display_rate`: the refresh rate over the fewest whole refreshes per frame
/// that keep it at or below the cap, or the refresh rate itself for
/// `DISPLAY_FRAME_CAP`. Without a known refresh rate, the cap as
/// chosen, and none for `DISPLAY_FRAME_CAP`.
fn frame_cap(cap: u32, display_rate: Option<u32>) -> Option<u32> {
    let Some(rate) = display_rate else {
        return (cap != DISPLAY_FRAME_CAP).then_some(cap);
    };
    let cap = match cap {
        DISPLAY_FRAME_CAP => rate,
        cap => cap.min(rate),
    };
    Some(rate / rate.div_ceil(cap))
}

/// The serde default of `Settings::game_mode`, which a handoff that predates
/// it lacks: macOS chose alone then.
fn game_mode() -> bool {
    true
}

/// The launch settings of the Windows installation `install` of `game`,
/// by its profile and the choices kept for it in Obelisk's `library`, for a
/// player whose locale is `locale`, such as `it_IT`, on a screen that
/// refreshes at `display_rate`. An installation without choices, or whose
/// file cannot be read, runs as its profile says; one pinned to an engine
/// runs on it. It reads the installation's folders for Easy Anti-Cheat, so it
/// blocks on a slow disk.
pub fn of(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    locale: Option<&str>,
    display_rate: Option<u32>,
) -> View {
    let choices = load(library, game, install);
    let resolved = resolve(library, game, install, &choices);
    View::new(
        library,
        game,
        install,
        &resolved,
        choices,
        locale,
        display_rate,
    )
}

/// Keeps `choices` for that installation, without those its profile or its
/// engine already gives, and returns its launch settings from its next
/// launch on, for a player whose locale is `locale`, on a screen that
/// refreshes at `display_rate`. No choice at all leaves no file. It reads the
/// installation's folders for Easy Anti-Cheat, so it blocks on a slow disk.
///
/// # Errors
/// Returns the filesystem error if the choices cannot be saved or cleared.
pub fn choose(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    locale: Option<&str>,
    display_rate: Option<u32>,
    choices: Choices,
) -> std::io::Result<View> {
    let choices = pinned(game, install, choices);
    let resolved = resolve(library, game, install, &choices);
    let choices = choices.normalized(&resolved.profile);
    save(library, install, &choices)?;
    Ok(View::new(
        library,
        game,
        install,
        &resolved,
        choices,
        locale,
        display_rate,
    ))
}

/// The profile of `game`, installed as `install`, run with `choices`. Only a
/// backend that takes DLSS on MetalFX, with a runtime in Obelisk's `library`
/// that has D3DMetal's NGX, has the installation searched for DLSS, which may
/// read thousands of folders.
fn resolve(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    choices: &Choices,
) -> profile::Resolution {
    let mut resolved = profile::resolve(game, install.folder());
    resolved.profile.dlss = choices
        .apply(&resolved.profile)
        .takes(GraphicsOption::DlssOnMetalFx)
        && crate::wine::ships_nvngx(&crate::Locations::voile(library))
        && profile::ships_dlss(install.folder());
    resolved
}

/// The engine the Windows installation `install` of `game` runs on from
/// its next launch, as `of` gives it: its player's, else its profile's,
/// reading no more of the profile than that engine takes. Only a game its
/// table does not name has its installation read for Easy Anti-Cheat, which
/// blocks on a slow disk.
pub(crate) fn engine(library: &Path, game: profile::Game<'_>, install: Install<'_>) -> Engine {
    load(library, game, install)
        .engine
        .unwrap_or_else(|| profile::engine(game, install.folder()))
}

/// What starts `game` in the player's language, `locale` such as `it_IT`,
/// when the game reads its language from its command line rather than from
/// Windows, and the player put no language of their own in `chosen`, their
/// arguments. Rocket League, from Epic or Steam, takes `-language=` in any
/// case for the languages below; another one leaves it to choose. This is no
/// table field: the builds that read the table from `main` refuse an entry
/// with a field they do not know.
fn language_argument(game: profile::Game<'_>, chosen: &[String], locale: &str) -> Option<String> {
    let rocket_league = matches!(
        game,
        profile::Game::Epic {
            namespace: "9773aa1aa54f4f7b80e44bef04986cea",
            ..
        } | profile::Game::Steam { app_id: 252950 }
    );
    let chose = chosen
        .iter()
        .any(|argument| argument.to_ascii_lowercase().starts_with("-language="));
    if !rocket_league || chose {
        return None;
    }
    let value = match locale.split('_').next()? {
        "en" => "INT",
        "fr" => "FRA",
        "it" => "ITA",
        "de" => "DEU",
        _ => return None,
    };
    Some(format!("-language={value}"))
}

/// What the player changed from the profile. A missing choice follows the
/// profile, or the engine's defaults on another engine than the profile's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// What the player adds to the game's command line, as typed: split on
    /// the spaces outside double quotes, after the storefront's arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<Engine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphics: Option<Graphics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ray_tracing: Option<bool>,
    /// Wine's own Direct3D over OpenGL instead of the backend. Apart from
    /// `graphics`, so a file that keeps it still opens in an older build.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub compatibility: bool,
    /// Only `Some(true)` is kept: no profile turns it on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dlss_on_metalfx: Option<bool>,
    /// A plain integer, so an older build still reads the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render_percent: Option<u32>,
    /// MetalFX Spatial upscales the game's picture on its way to the screen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub metalfx_spatial: bool,
    /// The game queues at most one frame ahead of the screen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub low_latency: bool,
    /// Wine lists the common display modes a screen lacks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub emulate_modes: bool,
    /// How far a mouse wheel's notch scrolls, in whole percent; a plain
    /// integer, so an older build still reads the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_percent: Option<u16>,
    /// Metal's Performance HUD shows over the game, whatever renders it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub performance_hud: bool,
    /// False where the profile leaves Game Mode to macOS, true where the
    /// profile keeps it off: only what differs from the profile is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_mode: Option<bool>,
    /// The most frames a second the player wants, `DISPLAY_FRAME_CAP` for
    /// the screen's refresh rate, as chosen: the screen may change before
    /// the game starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_cap: Option<u32>,
    /// Environment variables the player gives the game's Wine, over its
    /// profile's. One Obelisk sets itself, or that loads code, is refused
    /// as it is in a profile.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    /// How Wine loads the DLLs the player names, over its profile's, as
    /// `WINEDLLOVERRIDES` spells it. A DLL Obelisk sets itself is refused.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dll_overrides: BTreeMap<String, String>,
}

/// What translates a game's x86 code on one engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Translator {
    Rosetta,
    Fex,
}

/// One of a graphics backend's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsOption {
    RayTracing,
    /// For a game whose installation ships DLSS.
    DlssOnMetalFx,
    /// MetalFX Spatial upscales the picture its swapchain presents.
    MetalFxSpatial,
    /// Its swapchain queues at most one frame ahead of the screen.
    LowLatency,
    /// Its frame rate holds to a cap.
    FrameCap,
}

/// What one engine offers, in the order the player sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineOffer {
    pub engine: Engine,
    pub translator: Translator,
    pub graphics: &'static [GraphicsOffer],
    /// The lowest render resolution it offers, up to all of the pixels; None
    /// when it offers none.
    pub lowest_render_percent: Option<u32>,
    /// Whether it can keep macOS's Game Mode off a game.
    pub game_mode: bool,
    /// Whether Wine's own Direct3D can render a game instead of a backend,
    /// through OpenGL.
    pub compatibility: bool,
    /// Whether its Wine can list display modes the screen lacks.
    pub emulate_modes: bool,
}

/// What one graphics backend offers on one engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphicsOffer {
    pub graphics: Graphics,
    pub options: &'static [GraphicsOption],
}

/// Every engine, the translator it has and the backends it renders with.
/// Rosetta's Wine takes D3DMetal's and DXMT's options and no render
/// resolution, and its Wine renders through OpenGL too; the Linux engine's
/// render servers take low input delay and a frame cap, and its Wine has
/// Neptune's Direct3D alone.
pub const ENGINES: [EngineOffer; 3] = [
    EngineOffer {
        engine: Engine::Rosetta,
        translator: Translator::Rosetta,
        graphics: &[
            GraphicsOffer {
                graphics: Graphics::D3DMetal,
                options: &[
                    GraphicsOption::RayTracing,
                    GraphicsOption::DlssOnMetalFx,
                    GraphicsOption::FrameCap,
                ],
            },
            GraphicsOffer {
                graphics: Graphics::Dxmt,
                options: &[
                    GraphicsOption::MetalFxSpatial,
                    GraphicsOption::LowLatency,
                    GraphicsOption::FrameCap,
                ],
            },
        ],
        lowest_render_percent: None,
        game_mode: true,
        compatibility: true,
        emulate_modes: true,
    },
    EngineOffer {
        engine: Engine::Linux,
        translator: Translator::Fex,
        graphics: &[
            GraphicsOffer {
                graphics: Graphics::Dxmt,
                options: &[GraphicsOption::LowLatency, GraphicsOption::FrameCap],
            },
            GraphicsOffer {
                graphics: Graphics::D3DMetal,
                options: &[GraphicsOption::LowLatency, GraphicsOption::FrameCap],
            },
        ],
        // wsd keeps the desktop at 640x480 pixels or more: on a Retina MacBook, below about 25 gives the same one.
        lowest_render_percent: Some(1),
        game_mode: true,
        compatibility: false,
        emulate_modes: false,
    },
    // Its runtime's DXMT reads the same DXMT_CONFIG and MetalFX variable as
    // Voile's; a low-latency option is not known to reach it.
    EngineOffer {
        engine: Engine::Arm64,
        translator: Translator::Fex,
        graphics: &[GraphicsOffer {
            graphics: Graphics::Dxmt,
            options: &[GraphicsOption::MetalFxSpatial, GraphicsOption::FrameCap],
        }],
        lowest_render_percent: None,
        game_mode: false,
        compatibility: false,
        emulate_modes: false,
    },
];

/// What `engine` offers.
pub fn offer(engine: Engine) -> &'static EngineOffer {
    ENGINES
        .iter()
        .find(|offer| offer.engine == engine)
        .expect("every engine has an offer")
}

impl EngineOffer {
    /// What `graphics` offers on this engine, when the engine renders with it.
    pub fn graphics(&self, graphics: Graphics) -> Option<&'static GraphicsOffer> {
        self.graphics
            .iter()
            .find(|offer| offer.graphics == graphics)
    }

    /// Whether this engine renders at `percent` of the screen's pixels: a
    /// whole percent from its lowest share to all of them.
    pub fn offers_render_percent(&self, percent: u32) -> bool {
        self.lowest_render_percent
            .is_some_and(|lowest| (lowest..=FULL_RENDER_PERCENT).contains(&percent))
    }
}

impl Choices {
    /// How the game of `profile` runs with these choices. A backend or a
    /// render resolution its engine does not offer falls back to the default
    /// one.
    fn apply(&self, profile: &Profile) -> Settings {
        let engine = self.engine.unwrap_or(profile.engine);
        let offered = offer(engine);
        let graphics = self
            .graphics
            .filter(|graphics| offered.graphics(*graphics).is_some())
            .unwrap_or(default_graphics(profile, engine));
        let options = default_options(profile, engine, graphics);
        let mut settings = Settings {
            engine,
            graphics,
            options: GraphicsOptions {
                ray_tracing: self.ray_tracing.unwrap_or(options.ray_tracing),
                dlss_on_metalfx: false,
            },
            compatibility: self.compatibility && offered.compatibility,
            metalfx_spatial: false,
            low_latency: false,
            emulate_modes: self.emulate_modes && offered.emulate_modes,
            scroll_percent: self
                .scroll_percent
                .filter(|percent| SCROLL_PERCENTS.contains(percent))
                .unwrap_or(NORMAL_SCROLL_PERCENT),
            executable: profile.executable.map(str::to_owned),
            replace_only: profile.replace_only.map(PathBuf::from),
            bootstrapper: profile.bootstrapper.clone(),
            profile_arguments: profile.arguments.to_vec(),
            arguments_unless: profile.arguments_unless.to_vec(),
            hide_avx: profile.hide_avx && engine == Engine::Rosetta,
            processes: profile.processes.and_then(|rules| rules.for_engine(engine)),
            arguments: crate::wine::command_line(self.arguments.as_deref().unwrap_or_default()),
            variables: over(profile.variables, self.allowed_variables()),
            dll_overrides: over(profile.dll_overrides, self.allowed_overrides()),
            performance_hud: self.performance_hud,
            render_percent: self
                .render_percent
                .filter(|percent| offered.offers_render_percent(*percent))
                .unwrap_or(FULL_RENDER_PERCENT),
            game_mode: self
                .game_mode
                .filter(|_| offered.game_mode)
                .unwrap_or(default_game_mode(profile, engine)),
            frame_cap: None,
            locale: None,
        };
        settings.metalfx_spatial =
            self.metalfx_spatial && settings.takes(GraphicsOption::MetalFxSpatial);
        settings.low_latency = self.low_latency && settings.takes(GraphicsOption::LowLatency);
        settings.options.dlss_on_metalfx = profile.dlss
            && self.dlss_on_metalfx.unwrap_or(options.dlss_on_metalfx)
            && settings.takes(GraphicsOption::DlssOnMetalFx);
        settings
    }

    fn for_display(&self, profile: &Profile, display_rate: Option<u32>) -> Settings {
        let mut settings = self.apply(profile);
        settings.frame_cap = self
            .frame_cap
            .filter(|_| settings.takes(GraphicsOption::FrameCap))
            .and_then(|cap| frame_cap(cap, display_rate));
        settings
    }

    /// Preview only the reset the player can accept. Never copy their command
    /// line, variables or DLL overrides.
    fn preview(
        &self,
        profile: &Profile,
        current: &Settings,
        display_rate: Option<u32>,
    ) -> Option<Self> {
        if current.engine == profile.engine
            && current.graphics == profile.graphics
            && !current.compatibility
        {
            return None;
        }
        let restored = Self {
            engine: None,
            graphics: None,
            compatibility: false,
            arguments: None,
            variables: Default::default(),
            dll_overrides: Default::default(),
            ..*self
        };
        Some(restored.for_display(profile, display_rate).rating_options())
    }

    /// These choices without those `profile` already gives, or the chosen
    /// engine gives by default, and without arguments that are only spaces.
    fn normalized(&self, profile: &Profile) -> Self {
        let applied = self.apply(profile);
        let graphics = default_graphics(profile, applied.engine);
        let options = default_options(profile, applied.engine, applied.graphics);
        Self {
            arguments: self
                .arguments
                .as_deref()
                .map(str::trim)
                .filter(|arguments| !arguments.is_empty())
                .map(str::to_owned),
            engine: (applied.engine != profile.engine).then_some(applied.engine),
            graphics: (applied.graphics != graphics).then_some(applied.graphics),
            ray_tracing: (applied.options.ray_tracing != options.ray_tracing)
                .then_some(applied.options.ray_tracing),
            compatibility: applied.compatibility,
            dlss_on_metalfx: (applied.options.dlss_on_metalfx != options.dlss_on_metalfx)
                .then_some(applied.options.dlss_on_metalfx),
            render_percent: (applied.render_percent != FULL_RENDER_PERCENT)
                .then_some(applied.render_percent),
            metalfx_spatial: applied.metalfx_spatial,
            low_latency: applied.low_latency,
            emulate_modes: applied.emulate_modes,
            scroll_percent: (applied.scroll_percent != NORMAL_SCROLL_PERCENT)
                .then_some(applied.scroll_percent),
            performance_hud: self.performance_hud,
            game_mode: (applied.game_mode != default_game_mode(profile, applied.engine))
                .then_some(applied.game_mode),
            frame_cap: self.frame_cap,
            variables: changed(profile.variables, self.allowed_variables()),
            dll_overrides: changed(profile.dll_overrides, self.allowed_overrides()),
        }
    }

    /// The player's variables a profile could set too, with a value that
    /// fits on one line of the game's log and in an environment.
    fn allowed_variables(&self) -> impl Iterator<Item = (String, String)> {
        self.variables
            .iter()
            .filter(|(name, value)| {
                profile::variable_allowed(name) && !value.contains(['\0', '\n', '\r'])
            })
            .map(|(name, value)| (name.clone(), value.clone()))
    }

    /// The player's DLL overrides a profile could set too, each DLL named as
    /// a profile names it: in lower case and without `.dll`, which Wine finds
    /// it by either way. So none names one of Obelisk's, and one replaces the
    /// profile's override of its DLL however it is spelled.
    fn allowed_overrides(&self) -> impl Iterator<Item = (String, String)> {
        self.dll_overrides.iter().filter_map(|(dll, mode)| {
            let lowered = dll.to_ascii_lowercase();
            let bare = lowered.strip_suffix(".dll").unwrap_or(&lowered);
            profile::dll_allowed(bare, mode).then(|| (bare.to_owned(), mode.clone()))
        })
    }

    /// Whether the player changed nothing.
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The profile's `own` entries with the player's `chosen` over them.
fn over(
    own: &BTreeMap<String, String>,
    chosen: impl Iterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    let mut entries = own.clone();
    entries.extend(chosen);
    entries
}

/// The player's `chosen` entries the profile's `own` does not already give.
fn changed(
    own: &BTreeMap<String, String>,
    chosen: impl Iterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    chosen
        .filter(|(name, value)| own.get(name) != Some(value))
        .collect()
}

/// What renders `profile`'s game on `engine` without choices: what its
/// profile says on the profile's engine, else that engine's default backend.
fn default_graphics(profile: &Profile, engine: Engine) -> Graphics {
    if engine == profile.engine {
        profile.graphics
    } else {
        Graphics::default_on(engine)
    }
}

/// Whether macOS may turn its Game Mode on for `profile`'s game on `engine`
/// without choices: always on an engine that cannot keep it off, else as its
/// profile says, whichever engine the profile names: Game Mode slows the
/// game, not one engine.
fn default_game_mode(profile: &Profile, engine: Engine) -> bool {
    !offer(engine).game_mode || profile.game_mode
}

/// The options the profile gives its own engine and backend; any other
/// pair starts from D3DMetal's own defaults.
fn default_options(profile: &Profile, engine: Engine, graphics: Graphics) -> GraphicsOptions {
    if engine == profile.engine && graphics == profile.graphics {
        profile.options
    } else {
        GraphicsOptions::default()
    }
}

/// The folder of every installation's launch settings in Obelisk's library.
const FOLDER: &str = "LaunchSettings";

/// The launch settings file of the installation `install`, in Obelisk's
/// `library`.
fn file(library: &Path, install: Install<'_>) -> Option<PathBuf> {
    let mut name = install.name()?.to_owned();
    name.push(".json");
    Some(library.join(FOLDER).join(name))
}

/// The player's choices for the installation `install`, on the engine it is
/// pinned to if it is. An installation without any, or whose file cannot be
/// read, has none.
fn load(library: &Path, game: profile::Game<'_>, install: Install<'_>) -> Choices {
    let choices = file(library, install)
        .and_then(|file| fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    pinned(game, install, choices)
}

/// `choices` on the engine `install` is pinned to, when it is.
fn pinned(game: profile::Game<'_>, install: Install<'_>, choices: Choices) -> Choices {
    Choices {
        engine: install.engine().or(choices.engine.filter(|engine| {
            *engine != Engine::Arm64 || !matches!(game, profile::Game::Xbox { .. })
        })),
        ..choices
    }
}

/// The player's choices for the installation `install`, with DLSS on
/// MetalFX off when its game failed early with it on after its player last
/// chose, as the file `stopped` its Game session left says, and whether it is
/// off for that. A player who turns it on again after keeps it.
fn without_stopped_dlss_on_metalfx(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    stopped: &Path,
) -> (Choices, bool) {
    let modified = |path: &Path| fs::metadata(path).and_then(|file| file.modified()).ok();
    let mut choices = load(library, game, install);
    let Some(at) = modified(stopped) else {
        return (choices, false);
    };
    if choices.dlss_on_metalfx != Some(true) {
        return (choices, true);
    }
    let chosen = file(library, install).and_then(|file| modified(&file));
    if chosen.is_some_and(|chosen| chosen > at) {
        return (choices, false);
    }
    choices.dlss_on_metalfx = None;
    (choices, true)
}

/// `of`, with DLSS on MetalFX off when the game failed early with it on, as
/// the file `stopped` its Game session left says, and
/// `dlss_on_metalfx_stopped` telling so. It changes no choice: the launch
/// that reads them keeps it through `stop_dlss_on_metalfx`.
pub(crate) fn of_after_stop(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    locale: Option<&str>,
    display_rate: Option<u32>,
    stopped: &Path,
) -> View {
    let (choices, dlss_on_metalfx_stopped) =
        without_stopped_dlss_on_metalfx(library, game, install, stopped);
    let resolved = resolve(library, game, install, &choices);
    View {
        dlss_on_metalfx_stopped,
        ..View::new(
            library,
            game,
            install,
            &resolved,
            choices,
            locale,
            display_rate,
        )
    }
}

/// Keeps DLSS on MetalFX off in the choices for the installation `install`
/// when `of_after_stop` turns it off.
pub(crate) fn stop_dlss_on_metalfx(
    library: &Path,
    game: profile::Game<'_>,
    install: Install<'_>,
    stopped: &Path,
) {
    let (choices, dlss_on_metalfx_stopped) =
        without_stopped_dlss_on_metalfx(library, game, install, stopped);
    if dlss_on_metalfx_stopped && choices != load(library, game, install) {
        let _ = save(library, install, &choices);
    }
}

/// Keeps `choices` for the installation `install`, but for the engine of one
/// pinned to it. No choice at all leaves no file.
fn save(library: &Path, install: Install<'_>, choices: &Choices) -> std::io::Result<()> {
    let Some(file) = file(library, install) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let choices = Choices {
        engine: choices.engine.filter(|_| install.engine().is_none()),
        ..choices.clone()
    };
    if choices.is_empty() {
        return remove(library, install);
    }
    fs::create_dir_all(library.join(FOLDER))?;
    obelisk_core::write_atomic(&file, &serde_json::to_vec_pretty(&choices)?)
}

/// Forgets the choices for the uninstalled installation `install`.
pub fn remove(library: &Path, install: Install<'_>) -> std::io::Result<()> {
    let Some(file) = file(library, install) else {
        return Ok(());
    };
    match fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// One installation's launch settings as its player sees them: how it runs,
/// what the player changed, how it runs without choices, and the oldest
/// Voile release it waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub settings: Settings,
    pub choices: Choices,
    /// Effective controls after restoring a matching table entry's engine
    /// and renderer. Generic defaults are not game recommendations.
    pub recommended: Option<Choices>,
    /// Only a compatible installation can opt in to Mach9. A previous
    /// choice keeps its prefix if a Voile rollback takes the engine away.
    pub arm64_available: bool,
    /// The engine its profile names.
    pub default_engine: Engine,
    /// What renders it on each engine without choices, in `ENGINES`' order.
    pub default_graphics: [Graphics; ENGINES.len()],
    /// The oldest Voile release its game runs in, as its profile says,
    /// whatever the player chose: its launch waits for one when an older one
    /// is in place.
    pub minimum_voile: Option<&'static str>,
    /// Its installation ships DLSS, and its backend and runtime can run it on
    /// MetalFX.
    pub dlss: bool,
    /// DLSS on MetalFX went off by itself: the game failed early with it on.
    pub dlss_on_metalfx_stopped: bool,
}

impl View {
    /// The launch settings of `game`, whose profile is `profile`, with
    /// `choices`, for a player whose locale is `locale`, on a screen that
    /// refreshes at `display_rate`. The player's frame cap stays for a
    /// backend that takes one.
    fn new(
        library: &Path,
        game: profile::Game<'_>,
        install: Install<'_>,
        resolved: &profile::Resolution,
        choices: Choices,
        locale: Option<&str>,
        display_rate: Option<u32>,
    ) -> Self {
        let profile = &resolved.profile;
        let mut settings = choices.for_display(profile, display_rate);
        let recommended = resolved
            .recommendation(install.engine())
            .and_then(|entry| choices.preview(entry, &settings, display_rate));
        settings.locale = locale.map(str::to_owned);
        let language =
            locale.and_then(|locale| language_argument(game, &settings.arguments, locale));
        settings.profile_arguments.extend(language);
        Self {
            settings,
            choices,
            recommended,
            arm64_available: !matches!(game, profile::Game::Xbox { .. })
                && Engine::arm64_available(library),
            default_engine: profile.engine,
            default_graphics: ENGINES.map(|offer| default_graphics(profile, offer.engine)),
            minimum_voile: profile.minimum_voile,
            dlss: profile.dlss,
            dlss_on_metalfx_stopped: false,
        }
    }
}

#[cfg(test)]
mod tests;
