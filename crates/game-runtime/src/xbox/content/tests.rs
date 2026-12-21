//! Xbox's part of the installations through their Content interface, with a
//! network the test stands in for and real folders in a temporary library.
use super::*;
use crate::{
    installations::Content as _,
    launch_shell::{SignIn, tests::folders},
};
use std::sync::Mutex;

const ACCOUNT: &str = "2533274790412952";
const PRODUCT: &str = "BQVQTL3PCH05";

/// What the test's Xbox network was asked, in order.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    /// The account signed out: asking for it fails.
    signed_out: Mutex<bool>,
}

impl Fake {
    fn call(&self, call: &str) {
        self.calls.lock().unwrap().push(call.into());
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Network for Fake {
    fn prepare(&self) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            self.call("prepare");
            Ok(())
        })
    }
    fn player(&self) -> BoxFuture<'_, Result<(String, String), Failure>> {
        Box::pin(async move {
            self.call("player");
            match *self.signed_out.lock().unwrap() {
                true => Err(Failure::Failed("backend.xbox.unauthorized".into())),
                false => Ok((ACCOUNT.into(), "record".into())),
            }
        })
    }
    fn download<'a>(
        &'a self,
        transfer: &'a Transfer<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<xbox_kit::client::Installation, Failure>> {
        Box::pin(async move {
            self.call(&format!("download {language}"));
            let product_id = &transfer.product.product_id;
            Ok(xbox_kit::client::Installation {
                product_id: product_id.clone(),
                xuid: ACCOUNT.into(),
                directory: transfer
                    .directory
                    .join(xbox_kit::client::installation_directory_name(product_id))
                    .to_string_lossy()
                    .into_owned(),
                platform: Platform::Windows,
                total_bytes: 100,
                content_id: "7a7853f9-b5fa-42f3-b02e-d57beacf4293".into(),
                version_id: "build-1".into(),
                version: "1.4.2.0".into(),
            })
        })
    }
    fn progress(&self) -> Option<TransferProgress> {
        None
    }
    fn cancel(&self) {
        self.call("cancel");
    }
    fn update_available<'a>(
        &'a self,
        _: &'a Receipt<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<bool, Failure>> {
        Box::pin(async move {
            self.call(&format!("update {language}"));
            Ok(true)
        })
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    locations: Locations,
    fake: Arc<Fake>,
    content: Content<Fake>,
}

impl Fixture {
    fn new() -> Self {
        let (root, locations) = folders(false);
        let fake = Arc::new(Fake::default());
        let saves = fake.clone();
        let content = Content::new(
            fake.clone(),
            Arc::new(move || saves.call("saved")),
            "fr-FR".into(),
            locations.clone(),
        );
        Self {
            _root: root,
            locations,
            fake,
            content,
        }
    }

    /// A Transfer of the game, whose build the storefront still picks.
    fn transfer(&self) -> Transfer<Xbox> {
        Transfer {
            product: Product {
                product_id: PRODUCT.into(),
            },
            name: "No Man's Sky".into(),
            platform: None,
            chosen: None,
            directory: self.locations.library.join("Games/Xbox"),
            version: Default::default(),
        }
    }
}

#[tokio::test]
async fn a_transfer_saves_renewed_credentials_first_and_installs_the_pc_build() {
    let fixture = Fixture::new();
    let transfer = fixture.transfer();
    // The Store serves no other build to pick.
    assert_eq!(
        fixture.content.begin(&transfer).await.unwrap(),
        Platform::Windows
    );
    let receipt = fixture.content.download(&transfer).await.unwrap();
    assert_eq!(receipt.product.product_id, PRODUCT);
    assert_eq!(receipt.name, "No Man's Sky");
    assert_eq!(receipt.platform, Platform::Windows);
    assert!(!receipt.needs_verification);
    assert_eq!(
        Path::new(&receipt.directory),
        fixture
            .locations
            .library
            .join("Games/Xbox/xbox-BQVQTL3PCH05-windows")
    );
    assert_eq!(
        fixture.content.directory_name(&receipt),
        "xbox-BQVQTL3PCH05-windows"
    );
    let calls = fixture.fake.calls();
    assert_eq!(&calls[..3], ["prepare", "saved", "download fr-FR"]);
}

#[tokio::test]
async fn an_update_check_names_the_store_s_requests_in_the_player_s_language() {
    let fixture = Fixture::new();
    let transfer = fixture.transfer();
    let receipt = fixture.content.download(&transfer).await.unwrap();
    assert!(fixture.content.update_available(&receipt).await.unwrap());
    assert!(fixture.fake.calls().contains(&"update fr-FR".to_owned()));
}

#[tokio::test]
async fn a_launch_signs_in_with_renewed_tokens_and_the_account_s_record() {
    let fixture = Fixture::new();
    let signing = Signing(fixture.fake.clone());
    let (account, credential) = signing.credential().await.unwrap();
    assert_eq!(account, ACCOUNT);
    assert_eq!(credential.record, "record");
    assert_eq!(fixture.fake.calls(), ["prepare", "player"]);

    // An account that signed out starts no game.
    *fixture.fake.signed_out.lock().unwrap() = true;
    assert!(signing.credential().await.is_err());
}

#[tokio::test]
async fn cancelling_stops_the_account_s_transfer() {
    let fixture = Fixture::new();
    fixture.content.cancel();
    assert_eq!(fixture.fake.calls(), ["cancel"]);
}

#[test]
fn a_game_session_of_a_build_runs_in_its_prefix_from_xbox_s_session_folder() {
    let fixture = Fixture::new();
    let receipt = Receipt {
        product: Product {
            product_id: PRODUCT.into(),
        },
        name: "No Man's Sky".into(),
        directory: "/library/Games/Xbox/xbox-BQVQTL3PCH05-windows".into(),
        platform: Platform::Windows,
        total_bytes: 100,
        needs_verification: false,
        version: Default::default(),
    };
    let prefix = PathBuf::from("/library/Prefixes/xbox-BQVQTL3PCH05-windows");
    let configuration = fixture
        .content
        .configuration(&receipt, Some(prefix.clone()));
    assert_eq!(configuration.product_id, PRODUCT);
    assert_eq!(configuration.title, "No Man's Sky");
    assert_eq!(configuration.prefix, Some(prefix));
    assert_eq!(
        configuration.session_directory,
        fixture.locations.library.join("XboxSessions")
    );
}

#[tokio::test]
async fn recovery_accepts_only_the_xbox_pc_build() {
    use crate::installations::Storefront as _;
    let fixture = Fixture::new();
    let mut installed = fixture
        .fake
        .download(&fixture.transfer(), "fr-FR")
        .await
        .unwrap();
    let directory = PathBuf::from(&installed.directory);
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join(obelisk_core::install::RECEIPT_FILE);
    std::fs::write(&file, serde_json::to_vec(&installed).unwrap()).unwrap();
    let receipt = Xbox::recover(&directory).unwrap();
    assert_eq!(receipt.game(), PRODUCT);
    assert!(receipt.needs_verification);
    installed.platform = Platform::Mac;
    std::fs::write(&file, serde_json::to_vec(&installed).unwrap()).unwrap();
    assert!(Xbox::recover(&directory).is_none());
}
