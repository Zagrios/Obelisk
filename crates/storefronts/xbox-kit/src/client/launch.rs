//! Resolve an installed Xbox build: the program its `MicrosoftGame.config`
//! names for a PC, which every game built with Microsoft's GDK ships at the
//! root of its package. Process execution remains in the native host.
use std::path::Path;

use obelisk_core::{
    install::read_file_bounded,
    installation::{self, InstallFailure},
    launch::{self, LaunchTarget},
    platform::Platform,
};
use serde::Deserialize;

use super::{Installation, valid_product_id};
use crate::XboxError;

/// The file a GDK game names its programs in.
const CONFIG: &str = "MicrosoftGame.config";
const MAX_CONFIG_BYTES: usize = 1024 * 1024;

/// The game an installation starts, from its receipt and its own files
/// alone. Nothing is fetched.
pub struct InstalledLaunch {
    pub target: LaunchTarget,
    pub installation: Installation,
    /// The Microsoft account application the game signs its player in as,
    /// when its configuration names one.
    pub msa_app_id: Option<String>,
}

#[derive(Deserialize)]
struct Config {
    #[serde(rename = "ExecutableList", default)]
    executables: Executables,
    #[serde(rename = "MSAAppId", default)]
    msa_app_id: Option<String>,
}

#[derive(Default, Deserialize)]
struct Executables {
    #[serde(rename = "Executable", default)]
    list: Vec<Executable>,
}

#[derive(Deserialize)]
struct Executable {
    #[serde(rename = "@Name", default)]
    name: String,
    #[serde(rename = "@TargetDeviceFamily", default)]
    family: Option<String>,
    #[serde(rename = "@IsDevOnly", default)]
    dev_only: Option<String>,
}

impl Executable {
    /// Whether a PC starts it: one for a PC, or for any device, that is not
    /// a developer's tool.
    fn for_pc(&self) -> bool {
        let pc = self.family.as_deref().is_none_or(|family| {
            family.eq_ignore_ascii_case("PC") || family.starts_with("Gaming.Desktop")
        });
        let dev_only = self
            .dev_only
            .as_deref()
            .is_some_and(|flag| flag.eq_ignore_ascii_case("true"));
        pc && !dev_only && !self.name.is_empty()
    }
}

/// What the installation in `directory` starts, from its receipt alone.
pub fn installed_launch(product_id: &str, directory: &Path) -> Result<InstalledLaunch, XboxError> {
    if !valid_product_id(product_id) {
        return Err(XboxError::Protocol);
    }
    let installed =
        installation::open::<Installation>(directory).map_err(|failure| match failure {
            InstallFailure::Io(_) => launch_error("directoryUnreadable"),
            failure => failure.into(),
        })?;
    let installation = installed
        .receipt
        .ok_or_else(|| launch_error("incompleteInstallation"))?;
    if installation.product_id != product_id || installation.platform != Platform::Windows {
        return Err(launch_error("incompleteInstallation"));
    }
    let config = config(&installed.root)?;
    let program = config
        .executables
        .list
        .iter()
        .find(|executable| executable.for_pc())
        .ok_or_else(|| launch_error("executableMissing"))?;
    let path = program.name.replace('\\', "/");
    let working_directory = Path::new(&path)
        .parent()
        .and_then(Path::to_str)
        .unwrap_or("");
    let target = launch::resolve(
        Platform::Windows,
        &installed.root,
        &path,
        "",
        working_directory,
    )
    .map_err(|error| launch_error(error.key_suffix()))?;
    Ok(InstalledLaunch {
        target,
        installation,
        msa_app_id: config.msa_app_id.filter(|id| !id.is_empty()),
    })
}

/// The game's configuration, whose file a package may spell in another case.
fn config(root: &Path) -> Result<Config, XboxError> {
    let name = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .find(|name| name.eq_ignore_ascii_case(CONFIG))
        .ok_or_else(|| launch_error("launchInfoMissing"))?;
    let bytes = read_file_bounded(&root.join(name), MAX_CONFIG_BYTES)?
        .ok_or_else(|| launch_error("launchInfoMissing"))?;
    let text = String::from_utf8_lossy(&bytes);
    // Some configurations start with a byte-order mark.
    quick_xml::de::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|_| launch_error("launchInfoInvalid"))
}

fn launch_error(suffix: &str) -> XboxError {
    XboxError::Service {
        message: format!("backend.xbox.launch.{suffix}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use obelisk_core::install::RECEIPT_FILE;

    use super::*;

    const CONFIG_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Game configVersion="1">
  <Identity Name="HelloGames.NoMansSky" Publisher="CN=Hello" Version="1.4.2.0"/>
  <ExecutableList>
    <Executable Name="Tools\Editor.exe" Id="Editor" TargetDeviceFamily="PC" IsDevOnly="true"/>
    <Executable Name="Binaries\XBOX\Game.exe" Id="Console" TargetDeviceFamily="Scarlett"/>
    <Executable Name="Binaries\NMS.exe" Id="Game" TargetDeviceFamily="PC"/>
  </ExecutableList>
  <MSAAppId>000000004C12AE6F</MSAAppId>
  <TitleId>3980DB5C</TitleId>
  <ShellVisuals DefaultDisplayName="No Man's Sky"/>
</Game>"#;

    /// An installation of the product, with `config` as its configuration
    /// and a program where the configuration names its PC's.
    fn installation(config: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let receipt = Installation {
            product_id: "BQVQTL3PCH05".into(),
            xuid: "2533274790412952".into(),
            directory: root.path().to_string_lossy().into_owned(),
            platform: Platform::Windows,
            total_bytes: 3,
            content_id: "7a7853f9-b5fa-42f3-b02e-d57beacf4293".into(),
            version_id: "build-1".into(),
            version: "1.4.2.0".into(),
        };
        fs::write(
            root.path().join(RECEIPT_FILE),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        fs::create_dir_all(root.path().join("Binaries")).unwrap();
        fs::write(root.path().join("Binaries/NMS.exe"), b"MZ").unwrap();
        if let Some(config) = config {
            // Packages spell the file's name in either case.
            fs::write(root.path().join("MicrosoftGame.Config"), config).unwrap();
        }
        root
    }

    #[test]
    fn the_game_is_the_program_its_configuration_names_for_a_pc() {
        let root = installation(Some(CONFIG_XML));
        let launch = installed_launch("BQVQTL3PCH05", root.path()).unwrap();
        let program = root.path().canonicalize().unwrap().join("Binaries/NMS.exe");
        assert_eq!(launch.target.executable, program.to_string_lossy());
        assert_eq!(
            launch.target.working_directory,
            program.parent().unwrap().to_string_lossy()
        );
        assert!(launch.target.arguments.is_empty());
        assert_eq!(launch.msa_app_id.as_deref(), Some("000000004C12AE6F"));
        assert_eq!(launch.installation.version_id, "build-1");
    }

    #[test]
    fn a_configuration_with_a_byte_order_mark_and_no_device_family_reads() {
        let config = "\u{feff}<Game configVersion=\"1\"><ExecutableList>\
            <Executable Name=\"Binaries\\NMS.exe\" Id=\"Game\"/></ExecutableList></Game>";
        let root = installation(Some(config));
        let launch = installed_launch("BQVQTL3PCH05", root.path()).unwrap();
        assert!(launch.target.executable.ends_with("Binaries/NMS.exe"));
        assert_eq!(launch.msa_app_id, None);
    }

    #[test]
    fn an_installation_that_names_no_program_obelisk_starts_is_refused() {
        let failed = |config: Option<&str>, product: &str| {
            let root = installation(config);
            match installed_launch(product, root.path()) {
                Err(XboxError::Service { message }) => message,
                Err(error) => error.to_string(),
                Ok(_) => "started".into(),
            }
        };
        assert_eq!(
            failed(None, "BQVQTL3PCH05"),
            "backend.xbox.launch.launchInfoMissing"
        );
        assert_eq!(
            failed(Some("<Game"), "BQVQTL3PCH05"),
            "backend.xbox.launch.launchInfoInvalid"
        );
        let console = r#"<Game><ExecutableList>
            <Executable Name="Game.exe" TargetDeviceFamily="XboxOne"/></ExecutableList></Game>"#;
        assert_eq!(
            failed(Some(console), "BQVQTL3PCH05"),
            "backend.xbox.launch.executableMissing"
        );
        let outside = r#"<Game><ExecutableList>
            <Executable Name="..\outside.exe" TargetDeviceFamily="PC"/></ExecutableList></Game>"#;
        assert_eq!(
            failed(Some(outside), "BQVQTL3PCH05"),
            "backend.xbox.launch.pathOutsideGame"
        );
        // Another product's installation.
        assert_eq!(
            failed(Some(CONFIG_XML), "9P8LR42PTRGJ"),
            "backend.xbox.launch.incompleteInstallation"
        );
    }
}
