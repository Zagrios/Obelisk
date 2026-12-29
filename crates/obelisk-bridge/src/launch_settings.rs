//! A Windows installation's launch settings across UniFFI: how its game runs
//! and what its player changed, with every engine's offer, so Swift shows the
//! Engine, CPU and GPU choices each engine allows without asking again.
use game_runtime::{
    launch_settings::{
        self, Choices, ENGINES, EngineOffer, GraphicsOffer, GraphicsOption, Translator, View,
    },
    wine::{Engine, Graphics},
};
use std::collections::HashMap;

/// How a Windows game runs from its next launch, and what its player can
/// change.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LaunchSettings {
    pub engine: LaunchEngine,
    pub graphics: LaunchGraphics,
    /// Direct3D 12 offers DirectX Raytracing, on D3DMetal.
    pub ray_tracing: bool,
    /// Wine's own Direct3D renders the game through OpenGL instead of
    /// `graphics`.
    #[uniffi(default = false)]
    pub compatibility: bool,
    /// The game's DLSS runs on MetalFX, on D3DMetal for a game that ships
    /// DLSS in a runtime that has D3DMetal's NGX: the backend then offers it.
    #[uniffi(default = false)]
    pub dlss_on_metalfx: bool,
    /// DLSS on MetalFX went off by itself: the game failed early with it on.
    #[uniffi(default = false)]
    pub dlss_on_metalfx_stopped: bool,
    /// The share of the screen's pixels the game renders at, in whole percent.
    pub render_percent: u32,
    /// MetalFX Spatial upscales the game's picture on its way to the screen.
    #[uniffi(default = false)]
    pub metalfx_spatial: bool,
    /// The game queues at most one frame ahead of the screen.
    #[uniffi(default = false)]
    pub low_latency: bool,
    /// Wine lists the common display modes the screen lacks.
    #[uniffi(default = false)]
    pub emulate_modes: bool,
    /// How far a mouse wheel's notch scrolls, in whole percent of Wine's own.
    #[uniffi(default = 100)]
    pub scroll_percent: u16,
    /// Metal's Performance HUD shows over the game, whatever renders it.
    pub performance_hud: bool,
    /// macOS may turn its Game Mode on for the game.
    pub game_mode: bool,
    /// The most frames a second the game shows, for the screen it starts on;
    /// None when uncapped.
    #[uniffi(default = None)]
    pub frame_cap: Option<u32>,
    /// The environment variables the game's Wine gets: its profile's, then
    /// the player's.
    #[uniffi(default)]
    pub variables: HashMap<String, String>,
    /// How its Wine loads some DLLs, by DLL: its profile's, then the
    /// player's.
    #[uniffi(default)]
    pub dll_overrides: HashMap<String, String>,
    /// What the player changed from what Obelisk knows of the game.
    pub choices: LaunchChoices,
    /// The engine the game runs on without choices.
    pub default_engine: LaunchEngine,
    /// Every engine, with what it offers and how the game runs there
    /// without choices.
    pub engines: Vec<LaunchEngineOffer>,
    /// Effective controls after restoring the game's matched profile, when different.
    #[uniffi(default = None)]
    pub recommended: Option<LaunchChoices>,
}

/// What the player changed; a missing choice follows Obelisk's defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct LaunchChoices {
    /// What the player adds to the game's command line, as typed.
    #[uniffi(default = None)]
    pub arguments: Option<String>,
    #[uniffi(default = None)]
    pub engine: Option<LaunchEngine>,
    #[uniffi(default = None)]
    pub graphics: Option<LaunchGraphics>,
    #[uniffi(default = None)]
    pub ray_tracing: Option<bool>,
    #[uniffi(default = false)]
    pub compatibility: bool,
    #[uniffi(default = None)]
    pub dlss_on_metalfx: Option<bool>,
    #[uniffi(default = None)]
    pub render_percent: Option<u32>,
    #[uniffi(default = false)]
    pub metalfx_spatial: bool,
    #[uniffi(default = false)]
    pub low_latency: bool,
    #[uniffi(default = false)]
    pub emulate_modes: bool,
    #[uniffi(default = None)]
    pub scroll_percent: Option<u16>,
    #[uniffi(default = false)]
    pub performance_hud: bool,
    #[uniffi(default = None)]
    pub game_mode: Option<bool>,
    /// The most frames a second, 0 for the screen's refresh rate.
    #[uniffi(default = None)]
    pub frame_cap: Option<u32>,
    /// Environment variables the game's Wine gets over its profile's. One
    /// Obelisk sets itself is refused.
    #[uniffi(default)]
    pub variables: HashMap<String, String>,
    /// How Wine loads the DLLs named, as `WINEDLLOVERRIDES` spells it, such
    /// as `n,b`. One Obelisk sets itself is refused.
    #[uniffi(default)]
    pub dll_overrides: HashMap<String, String>,
}

/// What runs a Windows game's Wine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LaunchEngine {
    /// Wine for macOS, under Rosetta.
    Rosetta,
    /// Wine for Linux, in voile-lkd's engine.
    Linux,
    /// Wine for arm64 macOS, with FEX inside it.
    Arm64,
}

/// What renders a Windows game's Direct3D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LaunchGraphics {
    D3dMetal,
    Dxmt,
}

/// What translates a game's x86 code on one engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LaunchTranslator {
    Rosetta,
    Fex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LaunchGraphicsOption {
    RayTracing,
    DlssOnMetalFx,
    MetalFxSpatial,
    LowLatency,
    FrameCap,
}

/// One engine's offer.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LaunchEngineOffer {
    pub engine: LaunchEngine,
    pub translator: LaunchTranslator,
    /// The backend the game renders with there without choices.
    pub default_graphics: LaunchGraphics,
    pub graphics: Vec<LaunchGraphicsOffer>,
    /// The lowest render resolution it offers, up to 100; None when it offers
    /// none.
    pub lowest_render_percent: Option<u32>,
    /// Whether it can keep macOS's Game Mode off a game.
    pub game_mode: bool,
    /// Whether Wine's own Direct3D can render a game there, through OpenGL.
    #[uniffi(default = false)]
    pub compatibility: bool,
    /// Whether its Wine can list display modes the screen lacks.
    #[uniffi(default = false)]
    pub emulate_modes: bool,
}

/// One backend's offer on one engine.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LaunchGraphicsOffer {
    pub graphics: LaunchGraphics,
    pub options: Vec<LaunchGraphicsOption>,
}

impl From<View> for LaunchSettings {
    fn from(view: View) -> Self {
        Self {
            engine: view.settings.engine.into(),
            graphics: view.settings.graphics.into(),
            ray_tracing: view.settings.options.ray_tracing,
            compatibility: view.settings.compatibility,
            dlss_on_metalfx: view.settings.options.dlss_on_metalfx,
            dlss_on_metalfx_stopped: view.dlss_on_metalfx_stopped,
            render_percent: view.settings.render_percent,
            metalfx_spatial: view.settings.metalfx_spatial,
            low_latency: view.settings.low_latency,
            emulate_modes: view.settings.emulate_modes,
            scroll_percent: view.settings.scroll_percent,
            performance_hud: view.settings.performance_hud,
            game_mode: view.settings.game_mode,
            frame_cap: view.settings.frame_cap,
            variables: view.settings.variables.into_iter().collect(),
            dll_overrides: view.settings.dll_overrides.into_iter().collect(),
            choices: view.choices.into(),
            recommended: view.recommended.map(Into::into),
            default_engine: view.default_engine.into(),
            engines: ENGINES
                .iter()
                .zip(view.default_graphics)
                .filter(|(offer, _)| offer.engine != Engine::Arm64 || view.arm64_available)
                .map(|(offer, default)| engine_offer(offer, default, view.dlss))
                .collect(),
        }
    }
}

/// `offer`, with DLSS on MetalFX only where the game can run it, as `dlss`
/// says.
fn engine_offer(offer: &EngineOffer, default: Graphics, dlss: bool) -> LaunchEngineOffer {
    LaunchEngineOffer {
        engine: offer.engine.into(),
        translator: match offer.translator {
            Translator::Rosetta => LaunchTranslator::Rosetta,
            Translator::Fex => LaunchTranslator::Fex,
        },
        default_graphics: default.into(),
        graphics: offer
            .graphics
            .iter()
            .map(|graphics| graphics_offer(graphics, dlss))
            .collect(),
        lowest_render_percent: offer.lowest_render_percent,
        game_mode: offer.game_mode,
        compatibility: offer.compatibility,
        emulate_modes: offer.emulate_modes,
    }
}

fn graphics_offer(offer: &GraphicsOffer, dlss: bool) -> LaunchGraphicsOffer {
    LaunchGraphicsOffer {
        graphics: offer.graphics.into(),
        options: offer
            .options
            .iter()
            .filter_map(|option| match option {
                GraphicsOption::RayTracing => Some(LaunchGraphicsOption::RayTracing),
                GraphicsOption::DlssOnMetalFx => {
                    dlss.then_some(LaunchGraphicsOption::DlssOnMetalFx)
                }
                GraphicsOption::MetalFxSpatial => Some(LaunchGraphicsOption::MetalFxSpatial),
                GraphicsOption::LowLatency => Some(LaunchGraphicsOption::LowLatency),
                GraphicsOption::FrameCap => Some(LaunchGraphicsOption::FrameCap),
            })
            .collect(),
    }
}

impl From<Choices> for LaunchChoices {
    fn from(choices: Choices) -> Self {
        Self {
            arguments: choices.arguments,
            engine: choices.engine.map(Into::into),
            graphics: choices.graphics.map(Into::into),
            ray_tracing: choices.ray_tracing,
            compatibility: choices.compatibility,
            dlss_on_metalfx: choices.dlss_on_metalfx,
            render_percent: choices.render_percent,
            metalfx_spatial: choices.metalfx_spatial,
            low_latency: choices.low_latency,
            emulate_modes: choices.emulate_modes,
            scroll_percent: choices.scroll_percent,
            performance_hud: choices.performance_hud,
            game_mode: choices.game_mode,
            frame_cap: choices.frame_cap,
            variables: choices.variables.into_iter().collect(),
            dll_overrides: choices.dll_overrides.into_iter().collect(),
        }
    }
}

impl From<LaunchChoices> for launch_settings::Choices {
    fn from(choices: LaunchChoices) -> Self {
        Self {
            arguments: choices.arguments,
            engine: choices.engine.map(Into::into),
            graphics: choices.graphics.map(Into::into),
            ray_tracing: choices.ray_tracing,
            compatibility: choices.compatibility,
            dlss_on_metalfx: choices.dlss_on_metalfx,
            render_percent: choices.render_percent,
            metalfx_spatial: choices.metalfx_spatial,
            low_latency: choices.low_latency,
            emulate_modes: choices.emulate_modes,
            scroll_percent: choices.scroll_percent,
            performance_hud: choices.performance_hud,
            game_mode: choices.game_mode,
            frame_cap: choices.frame_cap,
            variables: choices.variables.into_iter().collect(),
            dll_overrides: choices.dll_overrides.into_iter().collect(),
        }
    }
}

/// Keeps the refresh rate of the Mac's main screen, in hertz, which the frame
/// caps of the games launched from now on divide; 0 while it is unknown.
#[uniffi::export]
pub fn set_display_refresh_rate(hertz: u32) {
    launch_settings::set_display_rate(hertz);
}

impl From<Engine> for LaunchEngine {
    fn from(engine: Engine) -> Self {
        match engine {
            Engine::Rosetta => Self::Rosetta,
            Engine::Linux => Self::Linux,
            Engine::Arm64 => Self::Arm64,
        }
    }
}

impl From<LaunchEngine> for Engine {
    fn from(engine: LaunchEngine) -> Self {
        match engine {
            LaunchEngine::Rosetta => Self::Rosetta,
            LaunchEngine::Linux => Self::Linux,
            LaunchEngine::Arm64 => Self::Arm64,
        }
    }
}

impl From<Graphics> for LaunchGraphics {
    fn from(graphics: Graphics) -> Self {
        match graphics {
            Graphics::D3DMetal => Self::D3dMetal,
            Graphics::Dxmt => Self::Dxmt,
        }
    }
}

impl From<LaunchGraphics> for Graphics {
    fn from(graphics: LaunchGraphics) -> Self {
        match graphics {
            LaunchGraphics::D3dMetal => Self::D3DMetal,
            LaunchGraphics::Dxmt => Self::Dxmt,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_runtime::profile;

    #[test]
    fn a_game_s_settings_cross_with_every_engine_s_offer_and_default_backend() {
        let mut view = launch_settings::of(
            std::path::Path::new("/nowhere"),
            profile::Game::Steam { app_id: 42 },
            game_runtime::wine::Install::new(std::path::Path::new("/nowhere")),
            None,
            None,
        );

        assert_eq!(LaunchSettings::from(view.clone()).engines.len(), 2);
        view.arm64_available = true;
        let settings = LaunchSettings::from(view);

        assert_eq!(settings.engine, LaunchEngine::Rosetta);
        assert_eq!(settings.graphics, LaunchGraphics::D3dMetal);
        assert!(settings.ray_tracing);
        assert_eq!(settings.render_percent, 100);
        assert!(!settings.performance_hud);
        assert_eq!(settings.choices, LaunchChoices::default());
        let engines: Vec<_> = settings
            .engines
            .iter()
            .map(|offer| (offer.engine, offer.translator, offer.default_graphics))
            .collect();
        assert_eq!(
            engines,
            [
                (
                    LaunchEngine::Rosetta,
                    LaunchTranslator::Rosetta,
                    LaunchGraphics::D3dMetal
                ),
                (
                    LaunchEngine::Linux,
                    LaunchTranslator::Fex,
                    LaunchGraphics::Dxmt
                ),
                (
                    LaunchEngine::Arm64,
                    LaunchTranslator::Fex,
                    LaunchGraphics::Dxmt
                ),
            ]
        );
        assert_eq!(
            settings.engines[0].graphics[0].options,
            [
                LaunchGraphicsOption::RayTracing,
                LaunchGraphicsOption::FrameCap
            ]
        );
        let lowest: Vec<_> = settings
            .engines
            .iter()
            .map(|offer| offer.lowest_render_percent)
            .collect();
        assert_eq!(lowest, [None, Some(1), None]);
    }

    /// The settings `choices` give a game without a profile, kept in an
    /// empty library.
    fn chosen(choices: LaunchChoices) -> LaunchSettings {
        let library = tempfile::tempdir().unwrap();
        let view = launch_settings::choose(
            library.path(),
            profile::Game::Steam { app_id: 42 },
            game_runtime::wine::Install::new(std::path::Path::new("/nowhere")),
            None,
            None,
            choices.into(),
        )
        .unwrap();
        LaunchSettings::from(view)
    }

    #[test]
    fn compatibility_mode_crosses_both_ways_on_rosetta_alone() {
        let with = |engine| LaunchChoices {
            engine,
            compatibility: true,
            ..LaunchChoices::default()
        };

        let rosetta = chosen(with(None));
        assert!(rosetta.compatibility);
        assert!(rosetta.choices.compatibility);
        assert!(rosetta.engines[0].compatibility);
        let linux = chosen(with(Some(LaunchEngine::Linux)));
        assert!(!linux.compatibility);
        assert!(!linux.choices.compatibility);
        assert!(!linux.engines[1].compatibility);
    }

    #[test]
    fn metalfx_spatial_crosses_both_ways_behind_rosetta_s_dxmt_alone() {
        let with = |engine, graphics| LaunchChoices {
            engine: Some(engine),
            graphics: Some(graphics),
            metalfx_spatial: true,
            ..LaunchChoices::default()
        };

        let dxmt = chosen(with(LaunchEngine::Rosetta, LaunchGraphics::Dxmt));
        assert!(dxmt.metalfx_spatial);
        assert!(dxmt.choices.metalfx_spatial);
        assert_eq!(
            dxmt.engines[0].graphics[1].options,
            [
                LaunchGraphicsOption::MetalFxSpatial,
                LaunchGraphicsOption::LowLatency,
                LaunchGraphicsOption::FrameCap,
            ]
        );
        assert!(!chosen(with(LaunchEngine::Rosetta, LaunchGraphics::D3dMetal)).metalfx_spatial);
        assert!(!chosen(with(LaunchEngine::Linux, LaunchGraphics::Dxmt)).metalfx_spatial);
    }

    #[test]
    fn emulated_display_modes_cross_both_ways_on_rosetta_alone() {
        let settings = chosen(LaunchChoices {
            emulate_modes: true,
            ..LaunchChoices::default()
        });

        assert!(settings.emulate_modes);
        assert!(settings.choices.emulate_modes);
        let offered: Vec<bool> = settings
            .engines
            .iter()
            .map(|offer| offer.emulate_modes)
            .collect();
        assert_eq!(offered, [true, false]);
    }

    #[test]
    fn a_scroll_speed_crosses_both_ways() {
        let settings = chosen(LaunchChoices {
            scroll_percent: Some(200),
            ..LaunchChoices::default()
        });

        assert_eq!(settings.scroll_percent, 200);
        assert_eq!(settings.choices.scroll_percent, Some(200));
    }

    #[test]
    fn low_input_delay_crosses_both_ways() {
        let settings = chosen(LaunchChoices {
            engine: Some(LaunchEngine::Linux),
            low_latency: true,
            ..LaunchChoices::default()
        });

        assert!(settings.low_latency);
        assert!(settings.choices.low_latency);
        assert_eq!(
            settings.engines[1].graphics[0].options,
            [
                LaunchGraphicsOption::LowLatency,
                LaunchGraphicsOption::FrameCap
            ]
        );
    }

    #[test]
    fn a_frame_cap_crosses_as_chosen_and_as_the_game_runs() {
        let library = tempfile::tempdir().unwrap();
        let view = launch_settings::choose(
            library.path(),
            profile::Game::Steam { app_id: 42 },
            game_runtime::wine::Install::new(std::path::Path::new("/nowhere")),
            None,
            Some(144),
            LaunchChoices {
                frame_cap: Some(60),
                ..LaunchChoices::default()
            }
            .into(),
        )
        .unwrap();

        let settings = LaunchSettings::from(view);

        assert_eq!(settings.frame_cap, Some(48));
        assert_eq!(settings.choices.frame_cap, Some(60));
        assert!(
            settings
                .engines
                .iter()
                .flat_map(|offer| &offer.graphics)
                .all(|offer| offer.options.contains(&LaunchGraphicsOption::FrameCap))
        );
    }

    #[test]
    fn a_render_resolution_crosses_both_ways_and_only_the_linux_engine_keeps_it() {
        let library = tempfile::tempdir().unwrap();
        let choose = |choices: LaunchChoices| {
            let view = launch_settings::choose(
                library.path(),
                profile::Game::Steam { app_id: 42 },
                game_runtime::wine::Install::new(std::path::Path::new("/nowhere")),
                None,
                None,
                choices.into(),
            )
            .unwrap();
            LaunchSettings::from(view)
        };

        let linux = choose(LaunchChoices {
            engine: Some(LaunchEngine::Linux),
            render_percent: Some(50),
            ..LaunchChoices::default()
        });
        let rosetta = choose(LaunchChoices {
            render_percent: Some(50),
            ..LaunchChoices::default()
        });

        assert_eq!(linux.render_percent, 50);
        assert_eq!(linux.choices.render_percent, Some(50));
        assert_eq!(rosetta.render_percent, 100);
        assert_eq!(rosetta.choices, LaunchChoices::default());
    }

    #[test]
    fn dlss_on_metalfx_is_offered_and_crosses_both_ways_only_for_a_game_that_ships_dlss() {
        // A runtime with D3DMetal's NGX.
        let library = tempfile::tempdir().unwrap();
        let runtime = library.path().join("Voile/current");
        for file in ["bin/wine", "lib/d3dmetal/x86_64-windows/nvngx.dll"] {
            std::fs::create_dir_all(runtime.join(file).parent().unwrap()).unwrap();
            std::fs::write(runtime.join(file), "").unwrap();
        }
        let install = tempfile::tempdir().unwrap();
        let choose = |choices: LaunchChoices| {
            let view = launch_settings::choose(
                library.path(),
                profile::Game::Steam { app_id: 42 },
                game_runtime::wine::Install::new(install.path()),
                None,
                None,
                choices.into(),
            )
            .unwrap();
            LaunchSettings::from(view)
        };
        let on = LaunchChoices {
            dlss_on_metalfx: Some(true),
            ..LaunchChoices::default()
        };

        let without = choose(on.clone());
        assert!(!without.dlss_on_metalfx);
        assert_eq!(
            without.engines[0].graphics[0].options,
            [
                LaunchGraphicsOption::RayTracing,
                LaunchGraphicsOption::FrameCap
            ]
        );

        std::fs::write(install.path().join("nvngx_dlss.dll"), b"").unwrap();
        let with = choose(on);
        assert!(with.dlss_on_metalfx);
        assert_eq!(with.choices.dlss_on_metalfx, Some(true));
        assert_eq!(
            with.engines[0].graphics[0].options,
            [
                LaunchGraphicsOption::RayTracing,
                LaunchGraphicsOption::DlssOnMetalFx,
                LaunchGraphicsOption::FrameCap,
            ]
        );
        assert!(
            with.engines[1]
                .graphics
                .iter()
                .all(|offer| !offer.options.contains(&LaunchGraphicsOption::DlssOnMetalFx))
        );
    }

    #[test]
    fn the_player_s_variables_and_dll_overrides_cross_both_ways_and_reserved_ones_stay_out() {
        let library = tempfile::tempdir().unwrap();
        let entries = |entries: &[(&str, &str)]| -> HashMap<String, String> {
            entries
                .iter()
                .map(|&(name, value)| (name.to_owned(), value.to_owned()))
                .collect()
        };

        let view = launch_settings::choose(
            library.path(),
            profile::Game::Steam { app_id: 42 },
            game_runtime::wine::Install::new(std::path::Path::new("/nowhere")),
            None,
            None,
            LaunchChoices {
                variables: entries(&[("DXMT_LOG_LEVEL", "info"), ("WINEPREFIX", "/tmp")]),
                dll_overrides: entries(&[("dinput8", "n"), ("mscoree", "n")]),
                ..LaunchChoices::default()
            }
            .into(),
        )
        .unwrap();
        let settings = LaunchSettings::from(view);

        assert_eq!(
            settings.choices.variables,
            entries(&[("DXMT_LOG_LEVEL", "info")])
        );
        assert_eq!(settings.choices.dll_overrides, entries(&[("dinput8", "n")]));
        assert_eq!(settings.variables, settings.choices.variables);
        assert_eq!(settings.dll_overrides, settings.choices.dll_overrides);
    }
}
