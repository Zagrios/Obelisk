use tokio::time::{Duration, timeout};

use super::*;

/// A host at a socket in a private folder, for a player who never signed in.
fn hosting() -> (tempfile::TempDir, Host, PathBuf) {
    let folder = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let socket = folder.path().join("xbox.sock");
    let player = Player {
        account: Account::new(reqwest::Client::new()),
    };
    let host = player.host(&socket).unwrap();
    (folder, host, socket)
}

/// An account that holds tickets, and tells which applications asked them.
#[derive(Clone, Default)]
struct Signed {
    asked: Arc<std::sync::Mutex<Vec<(String, bool)>>>,
}

impl Signed {
    const ANSWER: &str = "<MSATokenResponse><Token>t=user&amp;p=</Token><Expiry>1800000000</Expiry>\
        <DeviceRps>t=device</DeviceRps><DeviceExpiry>1800000600</DeviceExpiry></MSATokenResponse>";

    /// A host of this account at a socket in a private folder.
    fn hosting(&self) -> (tempfile::TempDir, Host, PathBuf) {
        let folder = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let socket = folder.path().join("xbox.sock");
        let host = Host::of(self.clone(), &socket).unwrap();
        (folder, host, socket)
    }
}

impl Tickets for Signed {
    async fn tickets(&self, client_id: &str, full_trust: bool) -> Result<SignInTickets, XboxError> {
        self.asked
            .lock()
            .unwrap()
            .push((client_id.to_owned(), full_trust));
        Ok(SignInTickets {
            user: "t=user&p=".into(),
            user_expiry: 1_800_000_000,
            device: "t=device".into(),
            device_expiry: 1_800_000_600,
        })
    }
}

/// Sends a frame of `kind` and reads the frame that answers it.
async fn asked(stream: &mut UnixStream, kind: u16, payload: &[u8]) -> io::Result<(u16, Vec<u8>)> {
    stream.write_all(&frame(kind, payload).unwrap()).await?;
    let mut header = [0; 8];
    stream.read_exact(&mut header).await?;
    assert_eq!(header[..4], FRAME_MAGIC.to_le_bytes());
    let kind = u16::from_le_bytes([header[4], header[5]]);
    let mut payload = vec![0; usize::from(u16::from_le_bytes([header[6], header[7]]))];
    stream.read_exact(&mut payload).await?;
    Ok((kind, payload))
}

#[test]
fn a_frame_is_its_magic_its_type_and_its_size_then_its_payload() {
    assert_eq!(
        frame(3, b"ab").unwrap(),
        [0x58, 0x53, 0x44, 0x58, 3, 0, 2, 0, b'a', b'b']
    );
    assert!(frame(1, &vec![0; MAX_PAYLOAD]).is_ok());
    assert!(frame(1, &vec![0; MAX_PAYLOAD + 1]).is_err());
}

#[tokio::test]
async fn a_ping_is_answered_with_what_it_carried() {
    let (_folder, _host, socket) = hosting();
    let mut stream = UnixStream::connect(&socket).await.unwrap();
    assert_eq!(
        asked(&mut stream, 1, b"hello").await.unwrap(),
        (2, b"hello".to_vec())
    );
    // The connection stays for the runtime's next request.
    assert_eq!(asked(&mut stream, 1, b"").await.unwrap(), (2, Vec::new()));
}

#[tokio::test]
async fn a_request_for_tickets_is_answered_with_those_of_the_application_it_names() {
    let account = Signed::default();
    let (_folder, _host, socket) = account.hosting();
    let mut stream = UnixStream::connect(&socket).await.unwrap();
    let request = "<MSATokenRequest><ClientId>000000004C12AE6F</ClientId>\
        <AllowUi>false</AllowUi><MSAFullTrust>true</MSAFullTrust></MSATokenRequest>";
    let (kind, answer) = asked(&mut stream, 3, request.as_bytes()).await.unwrap();
    assert_eq!(
        (kind, String::from_utf8(answer).unwrap().as_str()),
        (4, Signed::ANSWER)
    );
    assert_eq!(
        *account.asked.lock().unwrap(),
        [("000000004C12AE6F".to_owned(), true)]
    );
    // A name that could not name a request to Microsoft asks the account
    // nothing.
    let request = "<MSATokenRequest><ClientId>id&amp;scope=other</ClientId>\
        <AllowUi>false</AllowUi><MSAFullTrust>false</MSAFullTrust></MSATokenRequest>";
    assert_eq!(
        asked(&mut stream, 3, request.as_bytes()).await.unwrap(),
        (4, Vec::new())
    );
    assert_eq!(account.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_request_for_tickets_that_cannot_be_served_is_answered_empty() {
    let (_folder, _host, socket) = hosting();
    let mut stream = UnixStream::connect(&socket).await.unwrap();
    // An application's name that could not name a request to Microsoft.
    let request = "<MSATokenRequest><ClientId>id&amp;scope=other</ClientId>\
        <AllowUi>false</AllowUi><MSAFullTrust>false</MSAFullTrust></MSATokenRequest>";
    assert_eq!(
        asked(&mut stream, 3, request.as_bytes()).await.unwrap(),
        (4, Vec::new())
    );
}

#[tokio::test]
async fn what_no_runtime_says_ends_the_connection() {
    let (_folder, _host, socket) = hosting();
    for bytes in [
        // Another magic.
        vec![0, 0, 0, 0, 1, 0, 0, 0],
        // A type the host does not answer.
        frame(9, b"").unwrap(),
        // A request for tickets that is no request.
        frame(3, b"not xml").unwrap(),
    ] {
        let mut stream = UnixStream::connect(&socket).await.unwrap();
        stream.write_all(&bytes).await.unwrap();
        let mut answer = Vec::new();
        let ended = timeout(Duration::from_secs(5), stream.read_to_end(&mut answer)).await;
        assert!(matches!(ended, Ok(Ok(0))), "{bytes:?}");
    }
}

#[tokio::test]
async fn the_socket_is_the_owners_alone_and_goes_with_its_host() {
    let (_folder, host, socket) = hosting();
    let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(host);
    assert!(!socket.exists());
}

#[test]
fn a_record_that_holds_no_account_opens_no_player() {
    for record in ["", "{}", "not json", r#"{"user-DA":"{}"}"#] {
        assert!(
            matches!(Player::of(record), Err(XboxError::Unauthorized)),
            "{record}"
        );
    }
}

/// The contract with Voile, with nothing replaced but the account: the Xbox
/// runtime of Voile's Wine, loaded by a Windows program that signs in as a
/// game does, asks this host the tickets of the application the program's
/// `MicrosoftGame.config` names, and reads the answer as tickets.
#[tokio::test]
#[ignore = "runs voile-wine's voile/tests/xgameruntime-sign-in.c, built as the program OBELISK_XBOX_SIGN_IN names, under the wine WINE names in the prefix of WINEPREFIX, with the network closed to it"]
async fn live_the_runtime_of_voile_s_wine_is_handed_this_host_s_tickets() {
    let wine = std::env::var_os("WINE").expect("WINE names the wine of a Voile runtime");
    let program = std::env::var_os("OBELISK_XBOX_SIGN_IN").expect("OBELISK_XBOX_SIGN_IN");
    let account = Signed::default();
    let (folder, _host, socket) = account.hosting();
    let game = folder.path().join("game");
    std::fs::create_dir(&game).unwrap();
    std::fs::copy(program, game.join("Game.exe")).unwrap();
    std::fs::write(
        game.join("MicrosoftGame.config"),
        r#"<Game configVersion="1"><MSAAppId>000000004C12AE6F</MSAAppId><MSAFullTrust>true</MSAFullTrust></Game>"#,
    )
    .unwrap();
    let ran = tokio::task::spawn_blocking(move || {
        // The tickets are no real ones: Xbox Live stays out of the runtime's
        // reach, which only the host's socket is in.
        std::process::Command::new("/usr/bin/sandbox-exec")
            .args([
                "-p",
                "(version 1)(allow default)(deny network-outbound (remote ip))",
            ])
            .arg(wine)
            .arg(game.join("Game.exe"))
            .env("WINE_OBELISK_XBOX_SOCKET", socket)
            .env("WINEDEBUG", "-all,+xgameruntime")
            .output()
    })
    .await
    .unwrap()
    .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    let traced = String::from_utf8_lossy(&ran.stderr);
    println!("the program said: {said}");
    for line in traced.lines().filter(|line| line.contains("host")) {
        println!("the runtime traced: {line}");
    }
    assert_eq!(
        *account.asked.lock().unwrap(),
        [("000000004C12AE6F".to_owned(), true)]
    );
    // The runtime read the answer whole, as the frame that answers its own.
    let answered = format!("-> result 0, type 4, {} bytes", Signed::ANSWER.len());
    assert!(traced.contains(&answered), "{traced}");
    // With tickets in hand it went on to Xbox Live, and failed as Wine fails
    // to connect, not as the runtime fails without tickets.
    assert!(said.contains("nobody signed in: 0x80072efd"), "{said}");
}
