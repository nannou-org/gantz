//! One request per connection to `admin.sock`. Only the vault event loop
//! accesses the store. The listener waits for the result before replying.

use super::{
    Conf, Config, Dir, DirArgs, Socket, TicketServer, checked, lock, now, refused, vault_dir,
};
use gantz_collab::{PeerId, VaultAccess, VaultGrant, VaultPolicy, VaultTicket};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc;
use std::task::Waker;
use std::time::Instant;
#[cfg(unix)]
use {
    std::io::{self, ErrorKind, Read, Write},
    std::os::unix::net::UnixStream,
    std::sync::Arc,
    std::task::Wake,
    std::time::Duration,
};

#[cfg(all(test, unix))]
mod tests;

/// Keep revoked peers managed across restarts. They cannot pair with a ticket.
pub(super) type Grants = BTreeMap<PeerId, Option<VaultGrant>>;

pub(super) struct Server {
    pub(super) policy: VaultPolicy,
    grants: Grants,
    pending: mpsc::Receiver<Request>,
    pub(super) waker: Waker,
    pub(super) ready: mpsc::Receiver<()>,
    _socket: Socket,
}

#[cfg(unix)]
struct Notify(mpsc::SyncSender<()>);

struct Request {
    text: String,
    deadline: Instant,
    reply: mpsc::SyncSender<Result<String, String>>,
}

enum Action {
    Answer(String),
    Set(PeerId, Option<VaultGrant>),
}

const KEY: &str = "vault-grants";
#[cfg(unix)]
const SOCKET: &str = "admin.sock";
const MAX_REPLY: usize = 1024 * 1024;

impl Server {
    #[cfg(unix)]
    pub(super) fn start(dir: &Path, grants: Grants) -> Result<Self, String> {
        let policy = VaultPolicy::default();
        for (&peer, &grant) in &grants {
            policy.set(peer, grant);
        }
        let (notify, ready) = mpsc::sync_channel(1);
        let waker = Waker::from(Arc::new(Notify(notify)));
        let wake = waker.clone();
        let (send, pending) = mpsc::sync_channel(1);
        let socket = Socket::start(dir.join(SOCKET), move |mut stream| {
            let timeout = Duration::from_millis(500);
            let result = read(&mut stream, 128, timeout).and_then(|text| {
                let (reply, response) = mpsc::sync_channel(1);
                let wait = Duration::from_secs(4);
                let deadline = Instant::now() + wait;
                send.try_send(Request {
                    text,
                    reply,
                    deadline,
                })
                .map_err(|_| "vault admin unavailable")?;
                wake.wake_by_ref();
                response
                    .recv_timeout(wait)
                    .map_err(|_| "vault admin timeout")?
            });
            let reply = match result {
                Ok(text) if text.len() + 4 <= MAX_REPLY => format!("ok {text}\0"),
                Ok(_) => "error admin reply too long\0".to_string(),
                Err(e) => format!("error {e}\0"),
            };
            if let Err(e) = stream
                .set_write_timeout(Some(timeout))
                .and_then(|()| stream.write_all(reply.as_bytes()))
            {
                tracing::warn!("failed to answer vault admin request: {e}");
            }
        })?;
        Ok(Self {
            policy,
            grants,
            pending,
            waker,
            ready,
            _socket: socket,
        })
    }

    #[cfg(not(unix))]
    pub(super) fn start(_: &Path, _: Grants) -> Result<Self, String> {
        Err("vault administration needs Unix sockets".into())
    }

    /// A bad request fails only that request. A failed write stops the vault.
    pub(super) fn poll(
        &mut self,
        dir: &mut Dir,
        config: &Config,
        tickets: &TicketServer,
    ) -> Result<(), String> {
        let Ok(Request {
            text,
            reply,
            deadline,
        }) = self.pending.try_recv()
        else {
            return Ok(());
        };
        if Instant::now() >= deadline {
            return Ok(());
        }
        let answer = match self.action(config, tickets, &text) {
            Err(e) => Err(e),
            Ok(Action::Answer(text)) => Ok(text),
            Ok(Action::Set(peer, grant)) => {
                if let Err(e) = store_grant(dir, &mut self.grants, peer, grant) {
                    let _ = reply.send(Err(e.clone()));
                    return Err(e);
                }
                self.policy.set(peer, grant);
                Ok(match grant {
                    Some(_) => format!("Granted access to {}.", peer.to_hex()),
                    None => format!("Revoked {}.", peer.to_hex()),
                })
            }
        };
        let _ = reply.send(answer);
        Ok(())
    }

    fn action(
        &self,
        config: &Config,
        tickets: &TicketServer,
        request: &str,
    ) -> Result<Action, String> {
        let peer_id = |s: &str| s.parse::<PeerId>().map_err(|e| e.to_string());
        let words: Vec<_> = request.split_ascii_whitespace().collect();
        let (peer, grant) = match words.as_slice() {
            ["locator"] => {
                let ticket = lock(&tickets.ticket);
                let ticket = ticket
                    .as_ref()
                    .ok_or("the vault has no locator yet. Try again in a moment")?;
                let ticket = ticket
                    .parse::<VaultTicket>()
                    .map_err(|_| "invalid vault ticket")?;
                return Ok(Action::Answer(ticket.locator().to_string()));
            }
            ["grants"] => return self.list().map(Action::Answer),
            ["revoke", peer] => (peer_id(peer)?, None),
            ["grant", peer, access, until @ ..] => {
                let access = match *access {
                    "read" => VaultAccess::Read,
                    "write" => VaultAccess::Write,
                    _ => return Err("expected read or write".into()),
                };
                let expires = match until {
                    [] => None,
                    [time] => Some(time.parse().map_err(|_| "invalid expiry")?),
                    _ => return Err("expected one expiry".into()),
                };
                (peer_id(peer)?, Some(VaultGrant { access, expires }))
            }
            _ => return Err("invalid vault admin command".into()),
        };
        let id = peer.to_hex();
        if config.devices.contains_key(&peer) {
            return Err(format!(
                "{id} is a paired device. Stop the vault and run `gantz vault revoke {id}` to unpair it"
            ));
        }
        if grant.is_none() && !matches!(self.grants.get(&peer), Some(Some(_))) {
            return Err(format!("{id} has no grant"));
        }
        Ok(Action::Set(peer, grant))
    }

    fn list(&self) -> Result<String, String> {
        let now = now().as_secs();
        let mut lines = String::new();
        for (peer, grant) in &self.grants {
            let Some(grant) = grant else { continue };
            let access = match grant.access {
                VaultAccess::Read => "read",
                VaultAccess::Write => "write",
            };
            let expiry = match grant.expires {
                Some(end) if end <= now => format!("expired {end}"),
                Some(end) => format!("until {end}"),
                None => "no expiry".to_string(),
            };
            lines.push_str(&format!("{}  {access}  {expiry}\n", peer.to_hex()));
            if lines.len() > MAX_REPLY {
                return Err("too many grants to list".into());
            }
        }
        if lines.is_empty() {
            return Ok("No managed grants.".to_string());
        }
        lines.pop();
        Ok(lines)
    }
}

#[cfg(unix)]
impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        // One pending notification covers both queues.
        let _ = self.0.try_send(());
    }
}

pub(super) fn store_grant(
    dir: &mut Dir,
    grants: &mut Grants,
    peer: PeerId,
    grant: Option<VaultGrant>,
) -> Result<(), String> {
    grants.insert(peer, grant);
    checked(&mut dir.store, |s| gantz_store::save(s, KEY, grants))?;
    let id = peer.to_hex();
    match grant {
        Some(grant) => {
            tracing::info!(access = ?grant.access, expires = ?grant.expires, "granted vault access to {id}")
        }
        None => tracing::info!("revoked vault access for {id}"),
    }
    Ok(())
}

pub(super) fn load(dir: &Dir, config: Option<&Config>) -> Result<Grants, String> {
    let grants = gantz_store::load_strict::<Grants>(&dir.store, KEY)
        .map_err(|e| refused(&dir.path, e))?
        .unwrap_or_default();
    if let Some(config) = config
        && let Some(peer) = grants.keys().find(|&p| config.devices.contains_key(p))
    {
        return Err(refused(
            &dir.path,
            format!("{} is both managed and paired", peer.to_hex()),
        ));
    }
    Ok(grants)
}

pub(super) fn run(args: DirArgs, conf: &Conf, command: &str) -> Result<(), String> {
    let dir = vault_dir(&args, conf)?;
    let result = request(&dir, command)?
        .ok_or_else(|| format!("the vault in {} is not running", dir.display()))?;
    println!("{result}");
    Ok(())
}

/// Only a missing listener permits the offline path for `revoke`.
#[cfg(unix)]
pub(super) fn request(dir: &Path, command: &str) -> Result<Option<String>, String> {
    let path = dir.join(SOCKET);
    let at = |e: io::Error| format!("{}: {e}", path.display());
    let mut stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            return Ok(None);
        }
        Err(e) => return Err(at(e)),
    };
    let timeout = Duration::from_secs(5);
    stream.set_write_timeout(Some(timeout)).map_err(at)?;
    stream.write_all(command.as_bytes()).map_err(at)?;
    stream.shutdown(std::net::Shutdown::Write).map_err(at)?;
    let reply = read(&mut stream, MAX_REPLY, timeout)?;
    match reply.strip_suffix('\0').and_then(|s| s.split_once(' ')) {
        Some(("ok", text)) => Ok(Some(text.to_string())),
        Some(("error", text)) => Err(text.to_string()),
        _ => Err("invalid or incomplete vault admin reply".into()),
    }
}

#[cfg(unix)]
fn read(stream: &mut UnixStream, limit: usize, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or("vault admin timeout")?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|e| e.to_string())?;
        let n = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err("vault admin timeout".into());
            }
            Err(e) => return Err(e.to_string()),
        };
        if n == 0 {
            return String::from_utf8(bytes).map_err(|_| "invalid vault admin text".into());
        }
        if bytes.len() + n > limit {
            return Err("vault admin message too long".into());
        }
        bytes.extend_from_slice(&buf[..n]);
    }
}

#[cfg(not(unix))]
pub(super) fn request(_: &Path, _: &str) -> Result<Option<String>, String> {
    Ok(None)
}
