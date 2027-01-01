use super::*;
use crate::vault::{CONFIG_KEY, Device, Vault, load_config};
use gantz_collab::{Event, Handle, PairingSecret, Push, SessionId};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!(
        "gantz-admin-{}-{}",
        std::process::id(),
        SessionId::generate()
    ))
}

fn paired() -> Device {
    Device {
        app: "gantz".into(),
        proto: 1,
        paired: 10,
        seen: 10,
    }
}

#[test]
fn admin_reads_report_expired_deadlines_and_socket_timeouts_alike() {
    let (mut stream, _idle) = UnixStream::pair().unwrap();
    for timeout in [Duration::ZERO, Duration::from_millis(10)] {
        assert_eq!(
            read(&mut stream, 128, timeout).unwrap_err(),
            "vault admin timeout"
        );
    }
}

#[test]
fn the_admin_socket_wakes_an_idle_vault_and_persists_the_policy() {
    let path = temp_dir();
    let socket = path.join(SOCKET);
    let mut dir = Dir::create(&path).unwrap();
    let peer = PeerId([1; 32]);
    let device = PeerId([2; 32]);
    let reader = PeerId([3; 32]);
    let config = Config {
        id: SessionId::generate(),
        pairing: PairingSecret::generate(),
        devices: BTreeMap::from([(device, paired())]),
    };
    let secret = config.pairing;
    let id = config.id;
    checked(&mut dir.store, |s| {
        gantz_store::save(s, CONFIG_KEY, &config)
    })
    .unwrap();
    let grants = load(&dir, Some(&config)).unwrap();
    assert!(grants.is_empty());
    fs::write(&socket, "stale").unwrap();
    let (tx, events) = async_channel::unbounded();
    let (cmds, _commands) = async_channel::unbounded();
    let mut vault = Vault {
        tickets: TicketServer::start(&path).unwrap(),
        admin: Server::start(&path, grants).unwrap(),
        dir,
        handle: Handle { cmds, events },
        config,
        registry: Default::default(),
        persisted: Default::default(),
    };
    let mode = fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let policy = vault.admin.policy.clone();
    let client_dir = path.clone();
    let client = std::thread::spawn(move || {
        let run = |s: &str| request(&client_dir, s).map(Option::unwrap);
        assert!(run("ticket").is_err());
        assert!(run("locator").is_err());
        assert!(run(&"x".repeat(129)).is_err());
        assert!(run(&format!("grant {} write", device.to_hex())).is_err());
        assert!(run(&format!("revoke {}", device.to_hex())).is_err());
        let push = Push {
            name: "jam".parse().unwrap(),
            tip: Some(gantz_ca::ContentAddr::from([4; 32]).into()),
            base: None,
            objects: Default::default(),
            meta: None,
        };
        let hex = peer.to_hex();
        run(&format!("grant {hex} write")).unwrap();
        assert!(policy.allows_push(peer, &push));
        run(&format!("grant {hex} read")).unwrap();
        assert!(!policy.allows_push(peer, &push));
        run(&format!("grant {hex} write 1")).unwrap();
        assert!(run("grants").unwrap().contains("expired 1"));
        assert!(!policy.allows_push(peer, &push));
        run(&format!("revoke {hex}")).unwrap();
        assert!(policy.is_managed(peer));
        assert!(!run("grants").unwrap().contains(&hex));
        run(&format!("grant {} read", reader.to_hex())).unwrap();
        // A pairing already queued when a grant arrived cannot restore access.
        tx.try_send(Event::DeviceSeen {
            vault: id,
            peer,
            app: "old".into(),
            proto: 1,
            paired: true,
        })
        .unwrap();
    });
    vault.drive().unwrap();
    client.join().unwrap();
    assert!(!vault.config.devices.contains_key(&peer));
    drop(vault);
    assert!(!socket.exists());
    assert_eq!(request(&path, "grants").unwrap(), None);

    let dir = Dir::open(&path).unwrap();
    let mut config = load_config(&dir).unwrap().unwrap();
    assert!(config.pairing.matches(&secret));
    assert_eq!(config.devices.len(), 1);
    let grants = load(&dir, Some(&config)).unwrap();
    assert_eq!(grants[&peer], None);
    assert_eq!(
        grants[&reader],
        Some(VaultGrant {
            access: VaultAccess::Read,
            expires: None
        })
    );
    let server = Server::start(&path, grants).unwrap();
    assert!(server.policy.is_managed(peer));
    config.devices.insert(reader, paired());
    assert!(load(&dir, Some(&config)).is_err());
    drop(server);
    drop(dir);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn offline_revocation_preserves_other_grants_and_only_unpairing_rotates_the_secret() {
    let path = temp_dir();
    let mut dir = Dir::create(&path).unwrap();
    let writer = PeerId([1; 32]);
    let reader = PeerId([2; 32]);
    let device = PeerId([3; 32]);
    let config = Config {
        id: SessionId::generate(),
        pairing: PairingSecret::generate(),
        devices: BTreeMap::from([(device, paired())]),
    };
    let grant = |access| {
        Some(VaultGrant {
            access,
            expires: None,
        })
    };
    let grants = Grants::from([
        (writer, grant(VaultAccess::Write)),
        (reader, grant(VaultAccess::Read)),
    ]);
    checked(&mut dir.store, |s| {
        gantz_store::save(s, CONFIG_KEY, &config);
        gantz_store::save(s, KEY, &grants);
    })
    .unwrap();
    drop(dir);

    crate::vault::revoke(&path, writer).unwrap();
    assert!(crate::vault::revoke(&path, writer).is_err());
    let dir = Dir::open(&path).unwrap();
    let kept = load_config(&dir).unwrap().unwrap();
    assert!(kept.pairing.matches(&config.pairing));
    assert!(kept.devices.contains_key(&device));
    let saved = load(&dir, Some(&kept)).unwrap();
    assert_eq!(saved[&writer], None);
    assert_eq!(saved[&reader], grants[&reader]);
    drop(dir);

    crate::vault::revoke(&path, device).unwrap();
    let dir = Dir::open(&path).unwrap();
    let unpaired = load_config(&dir).unwrap().unwrap();
    assert!(!unpaired.pairing.matches(&config.pairing));
    assert!(unpaired.devices.is_empty());
    assert_eq!(load(&dir, Some(&unpaired)).unwrap(), saved);
    drop(dir);
    fs::remove_dir_all(path).unwrap();
}

#[test]
fn unreadable_grants_do_not_become_an_empty_policy() {
    let path = temp_dir();
    let mut dir = Dir::create(&path).unwrap();
    dir.store.set_string(KEY, "{").unwrap();
    assert!(load(&dir, None).unwrap_err().contains("left untouched"));
    drop(dir);
    fs::remove_dir_all(path).unwrap();
}
