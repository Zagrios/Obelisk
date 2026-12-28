//! One account's installations across UniFFI, for either storefront. Rust
//! keeps the Installation receipts, runs the Transfers, launches, uninstalls
//! and Cloud maintenance, and holds the account's Cloud question; Swift
//! presents the state and forwards the player's actions. Games cross as Swift
//! names them: a Steam app id, an Epic `namespace:app` pair or a GOG product
//! id; installations as their receipt's id.
use crate::{
    CloudChoice, CloudIndicator, GameSessionError, GameTransfer, LaunchChoices, LaunchEngine,
    LaunchGraphics, LaunchSettings, ObeliskLocations, SteamCredentials, SteamSession,
    StorefrontSessions, WebAccountSession,
    game_session::{Storefronts, blocking, shares_runtimes},
    steam_chat::SteamGameInvite,
    web_account,
};
use game_runtime::{
    Locations, epic, explain, gog,
    installations::{self, Installations, Report},
    sessions::{Sessions, Storefront as _},
    steam, xbox,
};
use obelisk_core::{Platform, Version, version::PastBuild};
use std::sync::Arc;

/// Which version of a game: the storefront's current one when it names
/// neither a branch nor a past build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, uniffi::Record)]
pub struct GameVersion {
    /// The storefront's line of builds it follows, such as Steam's `beta`;
    /// none for the one every player gets.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    /// The past build it holds, which never updates.
    #[uniffi(default = None)]
    pub build: Option<GamePastBuild>,
}

/// One past build of a game, as its storefront lists it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct GamePastBuild {
    pub id: String,
    /// What its publisher calls it; may be empty.
    pub name: String,
}

impl From<Version> for GameVersion {
    fn from(version: Version) -> Self {
        Self {
            branch: version.branch,
            build: version.build.map(|build| GamePastBuild {
                id: build.id,
                name: build.name,
            }),
        }
    }
}

impl From<GameVersion> for Version {
    fn from(version: GameVersion) -> Self {
        Self {
            branch: version.branch,
            build: version.build.map(|build| PastBuild {
                id: build.id,
                name: build.name,
            }),
        }
    }
}

/// One version of a game its storefront offers to install, for one build.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OfferedVersion {
    /// What an install of it names.
    pub version: GameVersion,
    /// What its publisher calls the build it serves, such as GOG's `2.31a`;
    /// empty when the storefront names none but its branch, as Steam.
    pub build_name: String,
    /// What its publisher says of it.
    pub description: Option<String>,
    /// The storefront's number of the build it serves now.
    pub build_id: Option<String>,
    /// When its build was published, in seconds since 1970.
    pub updated_at: Option<u64>,
    /// What it installs, when the storefront tells.
    pub size_bytes: Option<u64>,
}

/// One installation of the account, as its receipt records it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Installation {
    /// Names the installation in every action.
    pub id: String,
    pub game: String,
    pub name: String,
    pub directory: String,
    pub platform: GamePlatform,
    pub total_bytes: u64,
    /// A Transfer started over it and has not succeeded since.
    pub needs_verification: bool,
    /// The storefront offers a newer build than the installed one.
    pub update_available: bool,
    /// The version it holds.
    pub version: GameVersion,
}

/// Which of a game's builds: the Mac build or the Windows build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GamePlatform {
    Mac,
    Windows,
}

impl From<GamePlatform> for Platform {
    fn from(platform: GamePlatform) -> Self {
        match platform {
            GamePlatform::Mac => Self::Mac,
            GamePlatform::Windows => Self::Windows,
        }
    }
}

impl From<Platform> for GamePlatform {
    fn from(platform: Platform) -> Self {
        match platform {
            Platform::Mac => Self::Mac,
            Platform::Windows => Self::Windows,
        }
    }
}

/// What a storefront offers to install of one game.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GameOffer {
    /// With the depots of `language`. Steam picks the build the account can
    /// install as the Transfer starts: the Mac build when its game runs
    /// natively on Apple silicon, else the Windows build. An install of the
    /// build its player chose takes that one instead.
    Steam {
        app_id: u32,
        name: String,
        language: String,
    },
    /// Epic picks the build as Steam does.
    Epic {
        namespace: String,
        catalog_item_id: String,
        app_name: String,
        title: String,
    },
    /// GOG picks the build as Steam does.
    Gog { product_id: String, title: String },
    /// The Store serves an Xbox game's PC build alone.
    Xbox { product_id: String, title: String },
}

/// A failure the player sees, and what it is about.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum InstallationReport {
    /// A storefront's localization key.
    Storefront { key: String },
    /// The chosen folder could not be created.
    DownloadDirectory { message: String },
    /// An uninstall failed for this reason, a localization key.
    Uninstall { reason: String },
    /// A move into the games folder failed for this reason, a localization
    /// key or the system's message.
    Move { reason: String },
    /// The games folder's disk is not connected: this folder.
    GamesFolderUnavailable { path: String },
}

/// What may start now, of one kind of action.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum GameOpening {
    Closed,
    /// It may start, for any game but these.
    Open {
        except: Vec<String>,
    },
}

/// What the Reservation lets start now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct InstallationGate {
    /// A Transfer, which waits in the download queue.
    pub modify: GameOpening,
    /// An uninstall: no Transfer, launch or other uninstall of the storefront
    /// runs.
    pub uninstall: GameOpening,
    /// A launch: a Transfer holds only its own game, and those whose launch
    /// would need one.
    pub launch: GameOpening,
    pub maintain: GameOpening,
}

/// A storage warning, a localization key; `id` changes each time one is raised.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct InstallationWarning {
    pub id: u64,
    pub key: String,
}

/// Why a Cloud sync runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CloudSyncKind {
    /// Before a launch's game starts.
    Launch,
    /// After its game exited.
    Exit,
    /// On the player's request.
    Maintenance,
}

/// What a Cloud question asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CloudQuestionKind {
    /// Which saves to keep.
    Conflict,
    /// Whether to retry, cancel or launch anyway after a launch check failed.
    Failed,
}

/// The one Cloud question the account asks, until it has its answer.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CloudQuestion {
    pub decision_id: u64,
    pub kind: CloudQuestionKind,
    /// Localization key of what the sync reports.
    pub error: Option<String>,
    pub choices: Vec<CloudChoice>,
}

/// The account's Cloud sync running now, whichever asks.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CloudSync {
    pub game: String,
    pub kind: CloudSyncKind,
    /// Binds a cancellation to the sync as it shows now.
    pub decision_id: u64,
    /// It compares or transfers saves now.
    pub working: bool,
    /// Its Game session's control connection was lost: nothing reaches it.
    pub reconnecting: bool,
    /// The player may cancel it: a launch check still in progress.
    pub cancellable: bool,
    pub question: Option<CloudQuestion>,
}

/// A game's Cloud indicator.
#[derive(Clone, Debug, uniffi::Record)]
pub struct GameCloudIndicator {
    pub game: String,
    pub indicator: CloudIndicator,
}

/// Everything the account's installations present.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct InstallationsState {
    /// Grows with every change.
    pub revision: u64,
    pub installations: Vec<Installation>,
    pub transfer: Option<GameTransfer>,
    /// The game the last Transfer progress belongs to.
    pub transfer_game: Option<String>,
    pub downloading: bool,
    pub launching: bool,
    pub verifying_before_launch: bool,
    pub launch_game: Option<String>,
    pub uninstall_game: Option<String>,
    /// The game of the last Transfer begun that has no receipt yet: the one
    /// under way, or one that stopped, which the player can resume.
    pub resumable: Option<String>,
    /// The build of that Transfer, as far as it is known: the one settled,
    /// else the one its player chose.
    #[uniffi(default = None)]
    pub resumable_build: Option<GamePlatform>,
    /// The version of that Transfer.
    #[uniffi(default = None)]
    pub resumable_version: Option<GameVersion>,
    /// The new installations whose Transfer has not succeeded yet: the player
    /// resumes or discards each. None is an installed game.
    pub incomplete: Vec<Installation>,
    pub report: Option<InstallationReport>,
    pub warning: Option<InstallationWarning>,
    pub gate: InstallationGate,
    pub cloud_sync: Option<CloudSync>,
    /// The games whose Transfer waits in the download queue.
    pub queued: Vec<QueuedTransfer>,
}

/// A game whose Transfer waits in the download queue.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QueuedTransfer {
    pub game: String,
    /// The build it installs, where it is known before the storefront picks.
    pub build: Option<GamePlatform>,
    /// The version it installs.
    pub version: GameVersion,
}

/// How a storefront's games and offers cross UniFFI.
pub(crate) trait Named: installations::Storefront {
    fn name(game: &Self::Game) -> String;
    /// The game Swift names `name`.
    fn named(name: &str) -> Option<Self::Game>;
    fn offer(offer: GameOffer) -> Option<installations::Offer<Self>>;
}

impl Named for steam::Steam {
    fn name(game: &u32) -> String {
        game.to_string()
    }
    fn named(name: &str) -> Option<u32> {
        name.parse().ok()
    }
    fn offer(offer: GameOffer) -> Option<installations::Offer<Self>> {
        match offer {
            GameOffer::Steam {
                app_id,
                name,
                language,
            } => Some(installations::Offer {
                product: steam::Product { app_id, language },
                name,
                version: Version::current(),
            }),
            _ => None,
        }
    }
}

impl Named for epic::Epic {
    fn name(game: &epic::Store) -> String {
        format!("{}:{}", game.namespace, game.app_name)
    }
    /// An Epic namespace has no colon.
    fn named(name: &str) -> Option<epic::Store> {
        let (namespace, app_name) = name.split_once(':')?;
        Some(epic::Store {
            namespace: namespace.into(),
            app_name: app_name.into(),
        })
    }
    fn offer(offer: GameOffer) -> Option<installations::Offer<Self>> {
        match offer {
            GameOffer::Epic {
                namespace,
                catalog_item_id,
                app_name,
                title,
            } => Some(installations::Offer {
                product: epic::Product {
                    namespace,
                    catalog_item_id,
                    app_name,
                },
                name: title,
                version: Version::current(),
            }),
            _ => None,
        }
    }
}

impl Named for gog::Gog {
    fn name(game: &String) -> String {
        game.clone()
    }
    fn named(name: &str) -> Option<String> {
        gog_kit::client::valid_product_id(name).then(|| name.to_owned())
    }
    fn offer(offer: GameOffer) -> Option<installations::Offer<Self>> {
        match offer {
            GameOffer::Gog { product_id, title } => Some(installations::Offer {
                product: gog::Product { product_id },
                name: title,
                version: Version::current(),
            }),
            _ => None,
        }
    }
}

impl Named for xbox::Xbox {
    fn name(game: &String) -> String {
        game.clone()
    }
    fn named(name: &str) -> Option<String> {
        xbox_kit::client::valid_product_id(name).then(|| name.to_owned())
    }
    fn offer(offer: GameOffer) -> Option<installations::Offer<Self>> {
        match offer {
            GameOffer::Xbox { product_id, title } => Some(installations::Offer {
                product: xbox::Product { product_id },
                name: title,
                version: Version::current(),
            }),
            _ => None,
        }
    }
}

/// An installation as Swift shows it, under the id its actions name.
fn installation<S: Named>(receipt: installations::Receipt<S>, updates: &[String]) -> Installation {
    let (id, game) = (receipt.id(), S::name(&receipt.game()));
    Installation {
        update_available: updates.contains(&id),
        id,
        game,
        name: receipt.name,
        directory: receipt.directory,
        platform: receipt.platform.into(),
        total_bytes: receipt.total_bytes,
        needs_verification: receipt.needs_verification,
        version: receipt.version.into(),
    }
}

impl From<Report> for InstallationReport {
    fn from(report: Report) -> Self {
        match report {
            Report::Storefront(key) => Self::Storefront { key },
            Report::DownloadDirectory(message) => Self::DownloadDirectory { message },
            Report::Uninstall(reason) => Self::Uninstall { reason },
            Report::Move(reason) => Self::Move { reason },
            Report::GamesFolderUnavailable(path) => Self::GamesFolderUnavailable {
                path: path.to_string_lossy().into_owned(),
            },
        }
    }
}

fn opening<S: Named>(opening: installations::Opening<S::Game>) -> GameOpening {
    match opening {
        installations::Opening::Closed => GameOpening::Closed,
        installations::Opening::Open { except } => GameOpening::Open {
            except: except.iter().map(S::name).collect(),
        },
    }
}

fn state<S: Named>(state: installations::State<S>) -> InstallationsState {
    let name = |game: Option<S::Game>| game.as_ref().map(S::name);
    InstallationsState {
        revision: state.revision,
        installations: state
            .receipts
            .into_iter()
            .map(|receipt| installation(receipt, &state.updates))
            .collect(),
        transfer: state.transfer.map(Into::into),
        transfer_game: name(state.transfer_game),
        downloading: state.downloading,
        launching: state.launching,
        verifying_before_launch: state.verifying_before_launch,
        launch_game: name(state.launch_game),
        uninstall_game: name(state.uninstall_game),
        resumable: name(
            state
                .last_download
                .as_ref()
                .map(installations::Transfer::game),
        ),
        resumable_build: state
            .last_download
            .as_ref()
            .and_then(installations::Transfer::build)
            .map(Into::into),
        resumable_version: state
            .last_download
            .as_ref()
            .map(|transfer| transfer.version.clone().into()),
        incomplete: state
            .incomplete
            .into_iter()
            .map(|receipt| installation(receipt, &[]))
            .collect(),
        report: state.report.map(Into::into),
        warning: state
            .warning
            .map(|(id, key)| InstallationWarning { id, key }),
        gate: InstallationGate {
            modify: opening::<S>(state.gate.modify),
            uninstall: opening::<S>(state.gate.uninstall),
            launch: opening::<S>(state.gate.launch),
            maintain: opening::<S>(state.gate.maintain),
        },
        cloud_sync: state.cloud_sync.map(|sync| CloudSync {
            game: S::name(&sync.game),
            kind: match sync.kind {
                installations::SyncKind::Launch => CloudSyncKind::Launch,
                installations::SyncKind::Exit => CloudSyncKind::Exit,
                installations::SyncKind::Maintenance => CloudSyncKind::Maintenance,
            },
            decision_id: sync.decision_id,
            working: sync.working,
            reconnecting: sync.reconnecting,
            cancellable: sync.cancellable,
            question: sync.question.map(|question| CloudQuestion {
                decision_id: question.decision_id,
                kind: match question.kind {
                    installations::QuestionKind::Conflict => CloudQuestionKind::Conflict,
                    installations::QuestionKind::Failed => CloudQuestionKind::Failed,
                },
                error: question.error,
                choices: question.choices.into_iter().map(Into::into).collect(),
            }),
        }),
        queued: state
            .queued
            .iter()
            .map(|queued| QueuedTransfer {
                game: S::name(&queued.game),
                build: queued.build.map(Into::into),
                version: queued.version.clone().into(),
            })
            .collect(),
    }
}

fn install<S: Named>(
    installations: &Installations<S>,
    offer: GameOffer,
    build: Option<GamePlatform>,
    version: GameVersion,
) {
    let offer = S::offer(offer).map(|offer| installations::Offer {
        version: version.into(),
        ..offer
    });
    match (offer, build) {
        (Some(offer), Some(build)) => installations.install_build(offer, build.into()),
        (Some(offer), None) => installations.install(offer),
        (None, _) => {}
    }
}

fn cancel<S: Named>(installations: &Installations<S>, game: &str) {
    if let Some(game) = S::named(game) {
        installations.cancel(&game);
    }
}

fn lists<S: Named>(installations: &Installations<S>, games: &[String]) {
    installations.lists(named::<S>(games));
}

/// The games Swift names `names`, without those the storefront has none for.
fn named<S: Named>(names: &[String]) -> Vec<S::Game> {
    names.iter().filter_map(|name| S::named(name)).collect()
}

fn maintain_cloud<S: Named>(
    installations: &Installations<S>,
    game: &str,
    installation: Option<&str>,
) {
    if let Some(game) = S::named(game) {
        installations.maintain_cloud(game, installation);
    }
}

/// What a blocking call lost with its thread reports.
const FAILED: &str = "backend.steam.runtime.startFailed";
/// What a launch settings change that could not be kept reports.
const NOT_SAVED: &str = "backend.launchSettings.notSaved";

async fn launch_settings<S: Named>(
    installations: Installations<S>,
    installation: String,
    home: std::path::PathBuf,
) -> Result<Option<LaunchSettings>, GameSessionError> {
    let view = blocking(FAILED, move || {
        Ok(installations.launch_settings(&installation, &home))
    })
    .await?;
    Ok(view.map(Into::into))
}

async fn set_launch_settings<S: Named>(
    installations: Installations<S>,
    installation: String,
    home: std::path::PathBuf,
    choices: LaunchChoices,
) -> Result<Option<LaunchSettings>, GameSessionError> {
    let view = blocking(NOT_SAVED, move || {
        installations
            .set_launch_settings(&installation, &home, choices.into())
            .map_err(|_| game_runtime::sessions::Failure::Failed(NOT_SAVED.into()))
    })
    .await?;
    Ok(view.map(Into::into))
}

async fn answer<S: Named>(
    installations: Installations<S>,
    game: String,
    decision_id: u64,
    choice: CloudChoice,
) -> Result<(), GameSessionError> {
    let game = S::named(&game).ok_or_else(|| GameSessionError::new(S::INVALID_SESSION))?;
    blocking(FAILED, move || {
        installations.answer_cloud(&game, decision_id, choice.into())
    })
    .await
}

async fn indicators<S: Named>(
    installations: Installations<S>,
    games: Vec<String>,
) -> Result<Vec<GameCloudIndicator>, GameSessionError> {
    let games = named::<S>(&games);
    let indicators = blocking(FAILED, move || installations.cloud_indicators(&games)).await?;
    Ok(indicators
        .into_iter()
        .map(|(game, indicator)| GameCloudIndicator {
            game: S::name(&game),
            indicator: indicator.into(),
        })
        .collect())
}

/// What a Windows game's last run went wrong on, as its log says, and the
/// one change that may fix it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RunFinding {
    pub cause: RunCause,
    pub fix: Option<RunFix>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RunCause {
    /// Wine found no `dll`, which the game imports.
    MissingDll {
        dll: String,
    },
    IllegalInstruction,
    DeviceRemoved,
    OutOfMemory,
    /// The game asked DXMT for Direct3D 12.
    Direct3D12,
}

/// A change applied from the game's next launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RunFix {
    /// The prefix runs its prerequisites again.
    Prerequisites,
    Graphics {
        graphics: LaunchGraphics,
    },
    /// The game moves to `engine`, which starts it in its own Wine prefix.
    Engine {
        engine: LaunchEngine,
    },
    RenderPercent {
        percent: u32,
    },
}

impl From<explain::Finding> for RunFinding {
    fn from(finding: explain::Finding) -> Self {
        Self {
            cause: match finding.cause {
                explain::Cause::MissingDll { dll } => RunCause::MissingDll { dll },
                explain::Cause::IllegalInstruction => RunCause::IllegalInstruction,
                explain::Cause::DeviceRemoved => RunCause::DeviceRemoved,
                explain::Cause::OutOfMemory => RunCause::OutOfMemory,
                explain::Cause::Direct3D12 => RunCause::Direct3D12,
            },
            fix: finding.fix.map(|fix| match fix {
                explain::Fix::Prerequisites => RunFix::Prerequisites,
                explain::Fix::Graphics { graphics } => RunFix::Graphics {
                    graphics: graphics.into(),
                },
                explain::Fix::Engine { engine } => RunFix::Engine {
                    engine: engine.into(),
                },
                explain::Fix::RenderPercent { percent } => RunFix::RenderPercent { percent },
            }),
        }
    }
}

fn account<S: Named>(
    content: impl installations::Content<S> + 'static,
    sessions: Arc<Sessions<S>>,
    account: S::Account,
    receipts: String,
    locations: &Locations,
) -> Installations<S>
where
    S::Account: std::fmt::Display,
{
    debug_assert!(
        shares_runtimes(locations),
        "an account's installations name the runtime places of their sessions"
    );
    let queueing = installations::Queueing {
        queue: crate::downloads::queue().clone(),
        account: account.to_string(),
        name: <S as Named>::name,
    };
    Installations::new(
        Arc::new(content),
        sessions,
        account,
        receipts.into(),
        locations.home.clone(),
        crate::games_folder::shared(&locations.library),
        queueing,
    )
}

enum Account {
    Steam(Installations<steam::Steam>),
    Epic(Installations<epic::Epic>),
    Gog(Installations<gog::Gog>),
    Xbox(Installations<xbox::Xbox>),
}

/// Runs `$body` with the account's installations as `$installations`,
/// whichever storefront keeps them.
macro_rules! each {
    ($account:expr, $installations:ident => $body:expr) => {
        match &$account.account {
            Account::Steam($installations) => $body,
            Account::Epic($installations) => $body,
            Account::Gog($installations) => $body,
            Account::Xbox($installations) => $body,
        }
    };
}

/// One signed-in account's installed games and the actions on them.
#[derive(uniffi::Object)]
pub struct AccountInstallations {
    account: Account,
    locations: Locations,
}

#[uniffi::export(async_runtime = "tokio")]
impl AccountInstallations {
    /// The installations of the Steam account `session` signed in, whose
    /// receipts `receipts` keeps, for the whole sign-in: they reach Steam
    /// through the session's CM connection of the moment.
    #[uniffi::constructor]
    pub fn steam(
        session: Arc<SteamSession>,
        credentials: SteamCredentials,
        sessions: Arc<StorefrontSessions>,
        receipts: String,
        locations: ObeliskLocations,
    ) -> Result<Arc<Self>, GameSessionError> {
        let Storefronts::Steam(sessions) = &*sessions.sessions else {
            return Err(GameSessionError::new(steam::Steam::INVALID_SESSION));
        };
        let locations: Locations = (&locations).into();
        let steam_id = credentials.steam_id;
        let content = steam::content::Content::new(
            session.account.clone(),
            game_runtime::protocol::Credentials {
                steam_id,
                account_name: credentials.account_name,
                refresh_token: credentials.refresh_token,
            },
            locations.clone(),
        );
        let installations = account(content, sessions.clone(), steam_id, receipts, &locations);
        Ok(Arc::new(Self {
            account: Account::Steam(installations),
            locations,
        }))
    }

    /// The installations of the Epic or GOG account `account_id`, which
    /// `session` signed in. `language` names an Epic game's language at
    /// launch and the depots GOG's Transfers install, such as `fr-FR`. The
    /// session's own persistence saves the credentials their calls rotate.
    #[uniffi::constructor]
    pub fn web(
        session: Arc<WebAccountSession>,
        account_id: String,
        language: String,
        sessions: Arc<StorefrontSessions>,
        receipts: String,
        locations: ObeliskLocations,
    ) -> Result<Arc<Self>, GameSessionError> {
        let locations: Locations = (&locations).into();
        // Every account call waits until the credentials it rotated are saved.
        let account = match &session.account {
            web_account::Account::Epic(session) => {
                let Storefronts::Epic(sessions) = &*sessions.sessions else {
                    return Err(GameSessionError::new(epic::Epic::INVALID_SESSION));
                };
                let content = epic::content::Content::new(
                    session.client.clone(),
                    session.persistence.waiter(session.client.clone()),
                    account_id.clone(),
                    language,
                    locations.clone(),
                );
                Account::Epic(account(
                    content,
                    sessions.clone(),
                    account_id,
                    receipts,
                    &locations,
                ))
            }
            web_account::Account::Gog(session) => {
                let Storefronts::Gog(sessions) = &*sessions.sessions else {
                    return Err(GameSessionError::new(gog::Gog::INVALID_SESSION));
                };
                let content = gog::content::Content::new(
                    session.client.clone(),
                    session.persistence.waiter(session.client.clone()),
                    language,
                    locations.clone(),
                );
                Account::Gog(account(
                    content,
                    sessions.clone(),
                    account_id,
                    receipts,
                    &locations,
                ))
            }
            web_account::Account::Xbox(session) => {
                let Storefronts::Xbox(sessions) = &*sessions.sessions else {
                    return Err(GameSessionError::new(xbox::Xbox::INVALID_SESSION));
                };
                let content = xbox::content::Content::new(
                    session.client.clone(),
                    session.persistence.waiter(session.client.clone()),
                    language,
                    locations.clone(),
                );
                Account::Xbox(account(
                    content,
                    sessions.clone(),
                    account_id,
                    receipts,
                    &locations,
                ))
            }
        };
        Ok(Arc::new(Self { account, locations }))
    }

    pub fn state(&self) -> InstallationsState {
        each!(self, installations => state(installations.state()))
    }

    /// Waits for a revision newer than `after`, or returns at once.
    pub async fn changed(&self, after: u64) -> InstallationsState {
        each!(self, installations => state(installations.changed(after).await))
    }

    /// A DEBUG diagnostic holds the storefront while it runs.
    pub fn set_diagnostic(&self, running: bool) {
        each!(self, installations => installations.set_diagnostic(running))
    }

    /// Installs what `offer` names, or updates the game's installation; a
    /// Transfer of the game that stopped resumes instead. An offer of the
    /// other storefront does nothing. `build` is the one its player chose
    /// on the game's page, beside the other when that one is installed;
    /// without it the storefront picks. `version` is the one its player
    /// chose there, installed beside the others: the current one by default.
    pub fn install(&self, offer: GameOffer, build: Option<GamePlatform>, version: GameVersion) {
        each!(self, installations => install(installations, offer, build, version))
    }

    /// Verifies `installation`'s files and repairs or updates them in place;
    /// a Transfer of the game that stopped resumes instead. The player asked:
    /// every file is hashed again, whatever the last Transfer recorded.
    pub fn update(&self, installation: String) {
        each!(self, installations => installations.update(&installation))
    }

    /// The `games` the account's library lists now. Of those, the account
    /// holds the installations its storefront's other signed-in accounts
    /// hold: a game two of them own is installed once, for both.
    pub fn lists(&self, games: Vec<String>) {
        each!(self, installations => lists(installations, &games))
    }

    /// Asks the storefront which installations have a newer build, unless it
    /// was asked a short while ago.
    pub fn check_updates(&self) {
        each!(self, installations => installations.check_updates())
    }

    /// Whether each newer build installs as soon as it is known, rather
    /// than at the game's next launch.
    pub fn set_automatic_updates(&self, enabled: bool) {
        each!(self, installations => installations.set_automatic_updates(enabled))
    }

    /// Stops `game`'s Transfer, or its launch still preparing.
    pub fn cancel(&self, game: String) {
        each!(self, installations => cancel(installations, &game))
    }

    /// Launches `installation`, verifying it first only when it needs it.
    pub fn launch(&self, installation: String) {
        each!(self, installations => installations.launch(&installation))
    }

    /// Launches the Steam `installation` as `launch` does, its game joining
    /// `invite`: a friend's lobby or rich presence `connect` string.
    pub fn join(&self, installation: String, invite: SteamGameInvite) {
        let Account::Steam(installations) = &self.account else {
            return;
        };
        let Ok(join) = steam::Join::try_from(invite) else {
            return;
        };
        if join.valid() {
            installations.join(&installation, join);
        }
    }

    pub fn uninstall(&self, installation: String) {
        each!(self, installations => installations.uninstall(&installation))
    }

    /// Deletes the files of the incomplete `installation` and forgets it.
    pub fn discard(&self, installation: String) {
        each!(self, installations => installations.discard(&installation))
    }

    /// The launch settings of the Windows `installation`; `None` for a Mac
    /// build.
    pub async fn launch_settings(
        &self,
        installation: String,
    ) -> Result<Option<LaunchSettings>, GameSessionError> {
        let home = self.locations.home.clone();
        each!(self, installations => {
            launch_settings(installations.clone(), installation, home).await
        })
    }

    /// Keeps `choices` as the player's launch settings of the Windows
    /// `installation`, from its game's next launch, and returns them as they
    /// then apply. Its last run's finding goes.
    pub async fn set_launch_settings(
        &self,
        installation: String,
        choices: LaunchChoices,
    ) -> Result<Option<LaunchSettings>, GameSessionError> {
        let home = self.locations.home.clone();
        each!(self, installations => {
            set_launch_settings(installations.clone(), installation, home, choices).await
        })
    }

    /// What the last run of the Windows `installation` went wrong on, until
    /// its game launches again; `None` when its log told nothing plain.
    pub async fn run_finding(&self, installation: String) -> Option<RunFinding> {
        let home = self.locations.home.clone();
        each!(self, installations => {
            let installations = installations.clone();
            blocking(FAILED, move || Ok(installations.run_finding(&installation, &home)))
                .await
                .ok()
                .flatten()
                .map(Into::into)
        })
    }

    /// Applies the fix of that finding from the game's next launch, and
    /// forgets the finding. Returns whether there was one.
    pub async fn fix_run(&self, installation: String) -> Result<bool, GameSessionError> {
        let locations = self.locations.clone();
        each!(self, installations => {
            let installations = installations.clone();
            blocking(NOT_SAVED, move || {
                installations
                    .fix_run(&installation, &locations)
                    .map_err(|_| game_runtime::sessions::Failure::Failed(NOT_SAVED.into()))
            })
            .await
        })
    }

    /// Stops the account's Transfer, Cloud maintenance and launch still
    /// preparing.
    pub fn signed_out(&self) {
        each!(self, installations => installations.signed_out())
    }

    /// Syncs the game's Cloud saves: those of `installation`, or, when
    /// `None`, those the uninstalled game's saved context names.
    pub fn maintain_cloud(&self, game: String, installation: Option<String>) {
        each!(self, installations => maintain_cloud(installations, &game, installation.as_deref()))
    }

    /// Answers the Cloud question the game shows with `decision_id`, its
    /// maintenance's or its Game session's.
    pub async fn answer_cloud(
        &self,
        game: String,
        decision_id: u64,
        choice: CloudChoice,
    ) -> Result<(), GameSessionError> {
        each!(self, installations => answer(installations.clone(), game, decision_id, choice).await)
    }

    /// The Cloud indicators of `games`, and of every other game of the
    /// account with pending work, which Swift does not know about.
    pub async fn cloud_indicators(
        &self,
        games: Vec<String>,
    ) -> Result<Vec<GameCloudIndicator>, GameSessionError> {
        each!(self, installations => indicators(installations.clone(), games).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_cross_as_swift_names_them_and_back() {
        let store = epic::Store {
            namespace: "sandbox".into(),
            app_name: "game:with:colons".into(),
        };
        let name = <epic::Epic as Named>::name(&store);
        assert_eq!(name, "sandbox:game:with:colons");
        assert_eq!(<epic::Epic as Named>::named(&name), Some(store));
        assert_eq!(<epic::Epic as Named>::named("no-colon"), None);
        assert_eq!(<steam::Steam as Named>::named("620"), Some(620));
        assert_eq!(<steam::Steam as Named>::named("sandbox:game"), None);
        assert_eq!(
            <gog::Gog as Named>::named("1207658924").as_deref(),
            Some("1207658924")
        );
        assert_eq!(<gog::Gog as Named>::named("../1207658924"), None);
        assert_eq!(<gog::Gog as Named>::named("sandbox:game"), None);
    }

    #[test]
    fn an_installation_crosses_under_the_id_its_actions_name() {
        let receipt = installations::Receipt {
            product: epic::Product {
                namespace: "sandbox".into(),
                catalog_item_id: "catalog".into(),
                app_name: "game".into(),
            },
            name: "Fixture".into(),
            directory: "/library/Games/Epic/epic-hash-Windows".into(),
            platform: Platform::Windows,
            total_bytes: 7,
            needs_verification: true,
            version: Default::default(),
        };
        let installation = installation::<epic::Epic>(receipt, &["sandbox:game:Windows".into()]);
        assert_eq!(installation.id, "sandbox:game:Windows");
        assert_eq!(installation.game, "sandbox:game");
        assert_eq!(installation.platform, GamePlatform::Windows);
        assert!(installation.needs_verification);
        assert!(installation.update_available);
        let offer = GameOffer::Steam {
            app_id: 620,
            name: "Portal 2".into(),
            language: "french".into(),
        };
        assert_eq!(
            <epic::Epic as Named>::offer(offer.clone()),
            None,
            "an offer of the other storefront is refused"
        );
        assert_eq!(
            <steam::Steam as Named>::offer(offer).map(|offer| offer.product.app_id),
            Some(620)
        );
    }
}
