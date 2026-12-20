//! The small part of Discord's desktop RPC we use: handshake, set/clear
//! activity and keepalive. Never log replies: READY contains account data.

use std::io::{self, Read, Write};
#[cfg(unix)]
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Activity, Error};

const APPLICATION_ID: &str = "1584078151905185794";
const LOGO: &str = "https://raw.githubusercontent.com/Lyroxide/Ruqoku/main/packaging/icons/ruqoku.png";
const TIMEOUT: Duration = Duration::from_secs(2);
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = std::fs::File;

/// Discord sends a byte stream, not necessarily a whole reply in one read.
trait Transport: Send {
    fn send(&mut self, frame: &[u8]) -> io::Result<()>;
    fn read_for(&mut self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize>;
}

impl Transport for Stream {
    fn send(&mut self, frame: &[u8]) -> io::Result<()> {
        self.write_all(frame)
    }

    #[cfg(unix)]
    fn read_for(&mut self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.set_read_timeout(Some(timeout))?;
        self.read(bytes)
    }

    #[cfg(windows)]
    fn read_for(&mut self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.read(bytes) {
                Err(e)
                    if e.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_NO_DATA as i32)
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                result => return result,
            }
        }
    }
}

pub(super) struct Socket(Box<dyn Transport>);

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Unavailable
    }
}

impl Socket {
    pub(super) fn connect() -> Result<Self, Error> {
        Self::handshake(connect().ok_or(Error::Unavailable)?)
    }

    fn handshake(stream: impl Transport + 'static) -> Result<Self, Error> {
        let mut socket = Self(Box::new(stream));
        socket.exchange(HANDSHAKE, json!({ "v": 1, "client_id": APPLICATION_ID }))?;
        Ok(socket)
    }

    pub(super) fn show(&mut self, activity: &Activity) -> Result<(), Error> {
        self.exchange(
            FRAME,
            command(json!({
                "type": 0,
                "details": activity.details,
                "state": activity.state,
                "assets": { "large_image": LOGO, "large_text": activity.tooltip },
            })),
        )
    }

    pub(super) fn clear(&mut self) {
        // Closing the socket also removes the activity. Never wait for a
        // reply while quitting, or open a connection just to clear it.
        let _ = write_frame(self.0.as_mut(), FRAME, command(Value::Null).to_string().as_bytes());
    }

    pub(super) fn ping(&mut self) -> Result<(), Error> {
        self.exchange(PING, json!({}))
    }

    fn exchange(&mut self, op: u32, request: Value) -> Result<(), Error> {
        let stream = self.0.as_mut();
        write_frame(stream, op, request.to_string().as_bytes())?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let (reply, data) = read_frame(stream, deadline)?;
            match reply {
                PING => write_frame(stream, PONG, &data)?,
                PONG if op == PING => return Ok(()),
                CLOSE if op == HANDSHAKE => return Err(Error::Rejected),
                FRAME => {
                    let answer: Value = serde_json::from_slice(&data).map_err(|_| Error::Unavailable)?;
                    if answer["evt"] == "ERROR" {
                        return Err(Error::Rejected);
                    }
                    if (op == HANDSHAKE && answer["evt"] == "READY")
                        || (op == FRAME && answer["nonce"] == request["nonce"] && answer["cmd"] == "SET_ACTIVITY")
                    {
                        return Ok(());
                    }
                    // Unsolicited events are not acknowledgements.
                }
                _ => return Err(Error::Unavailable),
            }
        }
    }
}

fn command(activity: Value) -> Value {
    json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": std::process::id(), "activity": activity },
        "nonce": crate::timestamp::file_stamp(),
    })
}

fn write_frame(stream: &mut dyn Transport, opcode: u32, data: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(8 + data.len());
    frame.extend(opcode.to_le_bytes());
    frame.extend((data.len() as u32).to_le_bytes());
    frame.extend(data);
    stream.send(&frame)
}

fn read_frame(stream: &mut dyn Transport, deadline: Instant) -> Result<(u32, Vec<u8>), Error> {
    let mut header = [0; 8];
    read_exact(stream, &mut header, deadline)?;
    let [a, b, c, d, e, f, g, h] = header;
    let len = u32::from_le_bytes([e, f, g, h]);
    // The few replies we expect are small. Don't allocate an arbitrary
    // amount on the strength of a local socket's header.
    if len > 64 * 1024 {
        return Err(Error::Unavailable);
    }
    let mut body = vec![0; len as usize];
    read_exact(stream, &mut body, deadline)?;
    Ok((u32::from_le_bytes([a, b, c, d]), body))
}

fn read_exact(stream: &mut dyn Transport, mut bytes: &mut [u8], deadline: Instant) -> Result<(), Error> {
    while !bytes.is_empty() {
        let now = Instant::now();
        if now >= deadline {
            return Err(Error::Unavailable);
        }
        match stream.read_for(bytes, deadline - now) {
            Ok(0) => return Err(Error::Unavailable),
            Ok(n) => bytes = &mut bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Error::Unavailable),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn connect() -> Option<Stream> {
    let mut roots = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .peekable();
    let fallback = roots.peek().is_none().then(|| PathBuf::from("/tmp"));
    roots.chain(fallback).flat_map(socket_paths).find_map(|path| {
        let stream = Stream::connect(path).ok()?;
        (same_user(&stream) && stream.set_write_timeout(Some(TIMEOUT)).is_ok()).then_some(stream)
    })
}

#[cfg(unix)]
fn socket_paths(root: PathBuf) -> impl Iterator<Item = PathBuf> {
    // Native, Flatpak and Snap clients. Another client, or a socket left
    // behind by a crash, may already occupy slot zero.
    let folders = [
        "",
        "app/com.discordapp.Discord",
        "app/com.discordapp.DiscordCanary",
        "app/dev.vencord.Vesktop",
        ".flatpak/com.discordapp.Discord/xdg-run",
        ".flatpak/com.discordapp.DiscordCanary/xdg-run",
        ".flatpak/dev.vencord.Vesktop/xdg-run",
        "snap.discord",
        "snap.discord-canary",
    ];
    folders
        .into_iter()
        .map(move |folder| root.join(folder))
        .filter(|dir| dir.is_dir())
        .flat_map(|dir| (0..10).map(move |slot| dir.join(format!("discord-ipc-{slot}"))))
}

/// Check the connected peer, not a socket file another user might replace.
#[cfg(unix)]
#[allow(unsafe_code, reason = "UnixStream::peer_cred is unstable")]
fn same_user(stream: &Stream) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: geteuid has no preconditions.
    let user = unsafe { libc::geteuid() };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut peer = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut len = size_of_val(&peer) as libc::socklen_t;
        // SAFETY: the live socket and the size and address of peer are valid for SO_PEERCRED.
        let result = unsafe {
            libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut peer).cast(), &mut len)
        };
        result == 0 && peer.uid == user
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both outputs point to live locals of the required types.
        let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        result == 0 && uid == user
    }
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "std has no timeout for reads on a named pipe")]
fn connect() -> Option<Stream> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::ptr::null;
    use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
    use windows_sys::Win32::System::Pipes::{PIPE_NOWAIT, SetNamedPipeHandleState};

    (0..10).find_map(|slot| {
        let pipe = Stream::options()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(format!(r"\\?\pipe\discord-ipc-{slot}"))
            .ok()?;
        // SAFETY: pipe owns the handle, the mode is valid and we set no remote buffering options.
        let ok = unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_NOWAIT, null(), null()) };
        (ok != 0).then_some(pipe)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::Client;
    use crate::i18n::Lang;
    use std::sync::mpsc;

    // A private, cross-platform pair that deliberately splits every frame,
    // without opening a socket or depending on a running Discord client.
    struct Endpoint {
        outgoing: mpsc::Sender<u8>,
        incoming: mpsc::Receiver<u8>,
    }

    fn pair() -> (Endpoint, Endpoint) {
        let (to_a, a) = mpsc::channel();
        let (to_b, b) = mpsc::channel();
        (Endpoint { outgoing: to_b, incoming: a }, Endpoint { outgoing: to_a, incoming: b })
    }

    impl Transport for Endpoint {
        fn send(&mut self, frame: &[u8]) -> io::Result<()> {
            for &byte in frame {
                self.outgoing.send(byte).map_err(|_| io::ErrorKind::BrokenPipe)?;
            }
            Ok(())
        }

        fn read_for(&mut self, bytes: &mut [u8], timeout: Duration) -> io::Result<usize> {
            match self.incoming.recv_timeout(timeout) {
                Ok(byte) => {
                    bytes[0] = byte;
                    Ok(1)
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => Ok(0),
                Err(mpsc::RecvTimeoutError::Timeout) => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    fn receive(peer: &mut Endpoint, expected: u32) -> Value {
        let (op, bytes) = read_frame(peer, Instant::now() + TIMEOUT).unwrap();
        assert_eq!(op, expected);
        serde_json::from_slice(&bytes).unwrap()
    }

    fn answer(peer: &mut Endpoint, data: Value) {
        write_frame(peer, FRAME, data.to_string().as_bytes()).unwrap();
    }

    fn ready(peer: &mut Endpoint) {
        assert_eq!(receive(peer, HANDSHAKE), json!({ "v": 1, "client_id": "1584078151905185794" }));
        answer(peer, json!({ "cmd": "DISPATCH", "evt": "READY" }));
    }

    #[cfg(unix)]
    #[test]
    fn discovery_checks_other_slots_and_sandboxed_clients_after_the_native_client() {
        let dir = tempfile::tempdir().unwrap();
        let sandbox = dir.path().join("app/com.discordapp.Discord");
        std::fs::create_dir_all(&sandbox).unwrap();
        let mut paths = socket_paths(dir.path().to_owned());
        assert_eq!(paths.next().unwrap(), dir.path().join("discord-ipc-0"));
        assert!(paths.any(|path| path == dir.path().join("discord-ipc-9")));
        assert!(paths.any(|path| path == sandbox.join("discord-ipc-1")));
    }

    #[test]
    fn local_rpc_shares_only_the_status_and_logo_then_clears_without_reconnecting() {
        let (stream, mut peer) = pair();
        let server = std::thread::spawn(move || {
            ready(&mut peer);
            for count in [30, 31] {
                let request = receive(&mut peer, FRAME);
                assert_eq!(request["cmd"], "SET_ACTIVITY");
                assert_eq!(
                    request["args"],
                    json!({
                        "pid": std::process::id(),
                        "activity": {
                            "type": 0,
                            "details": "Writing a story",
                            "state": format!("{count} chars"),
                            "assets": { "large_image": LOGO, "large_text": format!("{count} chars") }
                        }
                    })
                );
                write_frame(&mut peer, PING, b"123").unwrap();
                assert_eq!(receive(&mut peer, PONG), 123);
                answer(&mut peer, json!({"cmd":"DISPATCH","evt":"CURRENT_USER_UPDATE"}));
                answer(&mut peer, json!({"cmd":"SET_ACTIVITY", "nonce":request["nonce"], "evt":null}));
            }
            let clear = receive(&mut peer, FRAME);
            assert_eq!(clear["cmd"], "SET_ACTIVITY");
            assert_eq!(clear["args"], json!({"pid":std::process::id(), "activity":null}));
        });
        let mut client = Client::default();
        let mut stream = Some(stream);
        for count in [None, Some(30), Some(30), Some(31), None, None] {
            let activity = count.map(|n| Activity::writing(Lang::En, None, n, None));
            client.update_with(activity.as_ref(), || false, || Socket::handshake(stream.take().unwrap())).unwrap();
        }
        server.join().unwrap();
    }

    #[test]
    fn a_cancelled_connection_never_sends_the_title() {
        let (stream, mut peer) = pair();
        let server = std::thread::spawn(move || {
            ready(&mut peer);
            assert_eq!(peer.read_for(&mut [0; 1], TIMEOUT).unwrap(), 0);
        });
        let activity = Activity::writing(Lang::En, Some("Not for sharing"), 7, None);
        Client::default().update_with(Some(&activity), || true, || Socket::handshake(stream)).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn an_idle_manuscript_is_reshared_after_discord_restarts() {
        let mut client = Client::default();
        let activity = Activity::writing(Lang::En, None, 7, None);
        for restart in [true, false] {
            let (stream, mut peer) = pair();
            let server = std::thread::spawn(move || {
                ready(&mut peer);
                let request = receive(&mut peer, FRAME);
                assert_eq!(request["args"]["activity"]["state"], "7 chars");
                answer(&mut peer, json!({"cmd":"SET_ACTIVITY", "nonce":request["nonce"]}));
                if restart {
                    receive(&mut peer, PING);
                    // The client exits without replying.
                }
            });
            client.update_with(Some(&activity), || false, || Socket::handshake(stream)).unwrap();
            if restart {
                client.connected.as_mut().unwrap().checked -= Duration::from_secs(16);
                let result = client.update_with(Some(&activity), || false, || panic!("already connected"));
                assert_eq!(result, Err(Error::Unavailable));
            }
            server.join().unwrap();
        }
    }

    #[test]
    fn a_rejected_activity_is_not_reported_as_shared_and_a_new_connection_can_recover() {
        let mut client = Client::default();
        let activity = Activity::writing(Lang::Ja, Some("月"), 2, None);
        for reject in [true, false] {
            let (stream, mut peer) = pair();
            let server = std::thread::spawn(move || {
                ready(&mut peer);
                let request = receive(&mut peer, FRAME);
                assert_eq!(request["args"]["activity"]["details"], "『月』を執筆中");
                answer(&mut peer, json!({"cmd":"SET_ACTIVITY", "nonce":"unrelated", "evt":null}));
                let event = reject.then_some("ERROR");
                answer(&mut peer, json!({"cmd":"SET_ACTIVITY", "nonce":request["nonce"], "evt":event}));
            });
            let result = client.update_with(Some(&activity), || false, || Socket::handshake(stream));
            assert_eq!(result, if reject { Err(Error::Rejected) } else { Ok(()) });
            server.join().unwrap();
        }
    }

    #[test]
    fn an_untrusted_length_is_refused_before_allocating_or_waiting_for_the_body() {
        let (mut stream, mut peer) = pair();
        peer.send(&FRAME.to_le_bytes()).unwrap();
        peer.send(&u32::MAX.to_le_bytes()).unwrap();
        assert_eq!(read_frame(&mut stream, Instant::now() + TIMEOUT), Err(Error::Unavailable));
    }
}
