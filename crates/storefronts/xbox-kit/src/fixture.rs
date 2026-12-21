//! Microsoft's services on a local socket, for the tests: they answer as
//! scripted and keep the requests they took.
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use serde_json::Value;

/// What the services answer the next request for `path`.
pub(crate) struct Reply {
    pub path: &'static str,
    pub status: u16,
    pub body: Value,
}

impl Reply {
    pub fn ok(path: &'static str, body: Value) -> Self {
        Self {
            path,
            status: 200,
            body,
        }
    }
}

/// One request the services took: its head and its body.
#[derive(Clone, Debug)]
pub(crate) struct Taken {
    pub head: String,
    pub body: String,
}

impl Taken {
    /// The path and query it asked.
    pub fn target(&self) -> &str {
        self.head.split_whitespace().nth(1).unwrap_or_default()
    }
}

pub(crate) struct Services {
    /// Where they answer, such as `http://127.0.0.1:49152`.
    pub base: String,
    requests: Arc<Mutex<Vec<Taken>>>,
    stop: Arc<AtomicBool>,
    serving: Option<thread::JoinHandle<()>>,
}

impl Services {
    /// Services that answer each request with the first reply left for its
    /// path, and fail the test on a request no reply is left for.
    pub fn answering(mut replies: Vec<Reply>) -> Self {
        Self::responding(move |request| {
            let path = request.target().split('?').next().unwrap_or_default();
            let index = replies
                .iter()
                .position(|reply| reply.path == path)
                .unwrap_or_else(|| panic!("no reply left for {path}"));
            replies.remove(index)
        })
    }

    pub fn responding(mut reply_for: impl FnMut(&Taken) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (taken, stopped) = (Arc::clone(&requests), Arc::clone(&stop));
        let serving = thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                let Ok((mut socket, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };
                // An accepted socket can inherit the listener's mode on macOS.
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let Some(request) = read_request(&mut socket) else {
                    continue;
                };
                let reply = reply_for(&request);
                taken.lock().unwrap().push(request);
                let body = reply.body.to_string();
                let answer = format!(
                    "HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    reply.status,
                    body.len(),
                );
                let _ = socket.write_all(answer.as_bytes());
            }
        });
        Self {
            base,
            requests,
            stop,
            serving: Some(serving),
        }
    }

    pub fn requests(&self) -> Vec<Taken> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(serving) = self.serving.take() {
            let _ = serving.join();
        }
    }
}

/// Reads one request, with the body its head announces.
fn read_request(socket: &mut impl Read) -> Option<Taken> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    let head_end = loop {
        if let Some(end) = bytes.windows(4).position(|end| end == b"\r\n\r\n") {
            break end + 4;
        }
        match socket.read(&mut buffer) {
            Ok(count) if count > 0 => bytes.extend_from_slice(&buffer[..count]),
            _ => return None,
        }
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while bytes.len() < head_end + length {
        match socket.read(&mut buffer) {
            Ok(count) if count > 0 => bytes.extend_from_slice(&buffer[..count]),
            _ => break,
        }
    }
    Some(Taken {
        head,
        body: String::from_utf8_lossy(&bytes[head_end..]).into_owned(),
    })
}
