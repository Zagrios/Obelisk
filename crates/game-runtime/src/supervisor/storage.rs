//! Private session-directory locks and bounded one-line packets.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

fn lock_file(root: &Path, name: &str) -> Result<File, Error> {
    crate::files::private_directory(root).map_err(|_| Error::Storage)?;
    let path = root.join(name);
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(Error::Storage);
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    Ok(file)
}

/// Busy only once the lock stays taken past the window in which a child that
/// another thread spawns shares it.
pub(crate) fn lock(root: &Path, name: &str) -> Result<File, Error> {
    let file = lock_file(root, name)?;
    cloud_vault::lock::try_lock(&file).map_err(|_| Error::Busy)?;
    Ok(file)
}

/// Wait for terminal teardown without polling. If the deadline expires, the
/// waiter retains start.lock until it finishes, preventing accumulated waiters
/// or a second launch racing an owner whose first record is not visible yet.
pub(crate) fn owner_released(root: &Path, starting: File) -> Result<File, Error> {
    let owner = lock_file(root, "owner.lock")?;
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = owner.lock().map_err(|_| Error::Storage);
        drop(owner);
        let _ = send.send(result.map(|()| starting));
    });
    receive
        .recv_timeout(std::time::Duration::from_secs(1))
        .map_err(|_| Error::Busy)?
}

/// The longest one-line packet, its line's end included: a command, a
/// record, a Steam launch's request.
const PACKET: usize = 65536;
/// The longest request a launch hands its supervisor. It may carry what the
/// supervisor signs in with, and an Xbox account's is the whole record of
/// its Microsoft tokens, some tens of kilobytes.
const REQUEST: usize = 1024 * 1024;

pub(crate) fn packet<T: serde::de::DeserializeOwned>(input: impl Read) -> Result<T, Error> {
    line(input, PACKET)
}

/// The request a launch handed over, as `send_request` wrote it.
pub(crate) fn request<T: serde::de::DeserializeOwned>(input: impl Read) -> Result<T, Error> {
    line(input, REQUEST)
}

/// One line of JSON of at most `limit` bytes.
fn line<T: serde::de::DeserializeOwned>(input: impl Read, limit: usize) -> Result<T, Error> {
    use std::io::BufRead;
    let mut bytes = Vec::new();
    std::io::BufReader::new(input.take(limit as u64 + 1)).read_until(b'\n', &mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::InvalidSession);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidSession)
}

/// Every control command names the protocol version it was written for.
#[derive(Serialize, Deserialize)]
struct Envelope<C> {
    version: u32,
    command: C,
}

pub(crate) fn send_command(output: &mut impl Write, command: &impl Serialize) -> Result<(), Error> {
    send(
        output,
        &Envelope {
            version: journal::VERSION,
            command,
        },
    )
}

pub(crate) fn command<C: serde::de::DeserializeOwned>(input: impl Read) -> Result<C, Error> {
    let envelope: Envelope<C> = packet(input)?;
    if envelope.version != journal::VERSION {
        return Err(Error::InvalidSession);
    }
    Ok(envelope.command)
}

pub(crate) fn send(output: &mut impl Write, value: &impl Serialize) -> Result<(), Error> {
    send_line(output, value, PACKET)
}

/// Hands a launch's request to its supervisor, which reads it with `request`.
pub(crate) fn send_request(output: &mut impl Write, value: &impl Serialize) -> Result<(), Error> {
    send_line(output, value, REQUEST)
}

/// Writes `value` as one line of JSON of at most `limit` bytes.
fn send_line(output: &mut impl Write, value: &impl Serialize, limit: usize) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::InvalidSession)?;
    if bytes.len() >= limit {
        return Err(Error::InvalidSession);
    }
    output.write_all(&bytes)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_and_a_request_are_each_held_to_their_own_length() {
        let sent = |text: &str, send: fn(&mut Vec<u8>, &String) -> Result<(), Error>| {
            let mut line = Vec::new();
            send(&mut line, &text.to_owned()).map(|()| line)
        };
        // A string's JSON is its text between two quotes.
        let longest = "a".repeat(PACKET - 3);
        let line = sent(&longest, send).unwrap();
        assert_eq!(line.len(), PACKET);
        assert_eq!(packet::<String>(&line[..]).unwrap(), longest);
        let longer = "a".repeat(PACKET - 2);
        assert!(matches!(sent(&longer, send), Err(Error::InvalidSession)));

        // What no packet holds, a request does, to its own length.
        let line = sent(&longer, send_request).unwrap();
        assert!(matches!(
            packet::<String>(&line[..]),
            Err(Error::InvalidSession)
        ));
        assert_eq!(request::<String>(&line[..]).unwrap(), longer);
        let longest = "a".repeat(REQUEST - 3);
        let line = sent(&longest, send_request).unwrap();
        assert_eq!(request::<String>(&line[..]).unwrap(), longest);
        let longer = "a".repeat(REQUEST - 2);
        assert!(matches!(
            sent(&longer, send_request),
            Err(Error::InvalidSession)
        ));
        // A line longer than a request is refused as it is read.
        let mut line = serde_json::to_vec(&longer).unwrap();
        line.push(b'\n');
        assert!(matches!(
            request::<String>(&line[..]),
            Err(Error::InvalidSession)
        ));
    }
}
