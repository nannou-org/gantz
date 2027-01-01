//! A one-shot vault client. Only `push` sends a write, after the read-only
//! link has finished. Graphs stay in data form throughout.

use crate::collab::now;
use crate::{Conf, headless};
use gantz_ca as ca;
use gantz_collab::{
    Command, Event, Handle, Identity, Infra, MetaChange, NameState, Push, RuntimeConfig, VaultId,
    VaultTicket, store,
};
use gantz_collab_sync::{self as sync, OpenHeads, Sessions, Synced, VaultStatus};
use gantz_edit::{codec::DataCodec, export, section};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(clap::Args)]
pub struct Args {
    /// The private identity file. Create it with `id`.
    #[arg(long, value_name = "PATH")]
    identity: PathBuf,
    /// The vault locator file. Required except for `id`.
    #[arg(long, value_name = "PATH")]
    locator: Option<PathBuf>,
    /// A self-hosted relay URL instead of the default infrastructure.
    #[arg(long, value_name = "URL")]
    relay: Option<String>,
    /// Dial the vault directly without public infrastructure or relays.
    #[arg(long, conflicts_with = "relay")]
    direct: bool,
    #[command(subcommand)]
    command: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Print the peer id in hex. Create a private identity if absent.
    Id,
    /// Print each name and its base revision, separated by a tab.
    List,
    /// Print an editable .gantz snapshot with its dependencies.
    Checkout { name: ca::Name },
    /// Read .gantz from stdin and push only NAME. Print the new revision.
    ///
    /// Include dependencies in the file unless they come from the embedded
    /// base or the current snapshot. Omitted descriptions and layouts stay.
    Push {
        name: ca::Name,
        /// The revision from `list`, or `new` to create a name.
        #[arg(long)]
        base: String,
    },
}

pub fn run(args: Args, conf: &Conf) -> Result<(), String> {
    let id = matches!(args.command, Action::Id);
    let identity =
        identity(&args.identity, id).map_err(|e| format!("{}: {e}", args.identity.display()))?;
    match &args.command {
        Action::Id => println!("{}", identity.peer_id().to_hex()),
        Action::List => {
            let (_, link, _) = fetch(&args, conf, identity, None)?;
            print_list(link.remote(), io::stdout().lock()).map_err(|e| e.to_string())?;
        }
        Action::Checkout { name } => {
            let (_, _, registry) = fetch(&args, conf, identity, Some(name))?;
            let snapshot = snapshot(&registry, name)?;
            let text = gantz_edit::format::to_string_named(&snapshot, conf.codec.data())
                .map_err(|e| e.to_string())?;
            io::stdout()
                .write_all(text.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        Action::Push { name, base } => {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .read_to_end(&mut bytes)
                .map_err(|e| format!("stdin: {e}"))?;
            if bytes.trim_ascii().is_empty() {
                return Err("stdin: expected a .gantz file".into());
            }
            let (handle, link, registry) = fetch(&args, conf, identity, Some(name))?;
            let renames = gantz_edit::base::renames(&conf.base_sources);
            let bases = headless::load_sources(
                &headless::base_sources(conf),
                &renames,
                gantz_edit::base::BASE_TIMESTAMP,
                &conf.codec,
            )
            .registry;
            let push = prepare_push(
                registry,
                name,
                base,
                &bytes,
                bases,
                &renames,
                conf.codec.data(),
            )?;
            let state = send_push(&handle, link.id, push)?;
            println!("{}", revision(state));
        }
    }
    Ok(())
}

fn fetch(
    args: &Args,
    conf: &Conf,
    identity: Identity,
    target: Option<&ca::Name>,
) -> Result<(Handle, sync::VaultLink, ca::Registry), String> {
    let path = args
        .locator
        .as_deref()
        .ok_or("pass --locator PATH to access the vault")?;
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ticket = text
        .trim()
        .parse::<VaultTicket>()
        .map_err(|e| format!("invalid locator: {e}"))?;
    if !ticket.is_locator() {
        return Err("pass a public vault locator instead of a pairing ticket".into());
    }
    let infra = if args.direct {
        Infra::Custom {
            relays: vec![],
            pkarr: None,
        }
    } else {
        sync::infra(args.relay.as_deref())
    };
    let config = RuntimeConfig {
        infra,
        app: conf.build.to_string(),
        ..Default::default()
    };
    let handle = gantz_collab::spawn(identity, config);
    let mut sessions = Sessions::default();
    sync::vault::link(
        &mut sessions,
        &handle,
        ticket,
        Synced::default(),
        Default::default(),
    )
    .map_err(|e| e.to_string())?;
    if let Some(name) = target {
        sessions
            .vault
            .as_mut()
            .ok_or("lost the vault link")?
            .follow_only(name.clone());
    }
    let mut registry = ca::Registry::default();
    wait_for_snapshot(&handle, &mut sessions, &mut registry, target.is_none())?;
    let link = sessions.vault.ok_or("lost the vault link")?;
    Ok((handle, link, registry))
}

fn identity(path: &Path, create: bool) -> io::Result<Identity> {
    match fs::read(path) {
        Ok(bytes) => {
            let key = bytes
                .try_into()
                .map_err(|_| io::Error::other("expected a 32-byte identity"))?;
            Ok(Identity::from_bytes(key))
        }
        Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = options.open(path)?;
            let identity = Identity::generate();
            file.write_all(&identity.to_bytes())?;
            Ok(identity)
        }
        Err(e) => Err(e),
    }
}

fn wait<T>(
    handle: &Handle,
    mut step: impl FnMut() -> Result<Option<T>, String>,
) -> Result<T, String> {
    let start = Instant::now();
    loop {
        if let Some(value) = step()? {
            return Ok(value);
        }
        if handle.events.is_closed() {
            return Err("the collab runtime stopped".into());
        }
        if start.elapsed() >= Duration::from_secs(60) {
            return Err("timed out waiting for the vault".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_snapshot(
    handle: &Handle,
    sessions: &mut Sessions,
    registry: &mut ca::Registry,
    list: bool,
) -> Result<(), String> {
    let open = OpenHeads::default();
    wait(handle, || {
        if list {
            // Stop at the watch snapshot. Polling would also start fetching histories.
            while let Ok(event) = handle.events.try_recv() {
                sync::handle_event(sessions, registry, handle, &open, event, &mut Vec::new());
            }
        } else {
            sync::poll(sessions, registry, handle, &open);
        }
        let link = sessions.vault.as_ref().ok_or("lost the vault link")?;
        match &link.status {
            VaultStatus::Connecting => return Ok(None),
            VaultStatus::Live => (),
            VaultStatus::Denied(reason) => return Err(format!("vault access denied: {reason}")),
            VaultStatus::Offline(error) => return Err(format!("vault offline: {error}")),
            VaultStatus::VaultOutdated => return Err("the vault needs an update".into()),
            VaultStatus::DeviceOutdated => return Err("the client needs an update".into()),
        }
        if let Some((name, error)) = link.failures.first_key_value() {
            return Err(format!("cannot fetch `{name}`: {error}"));
        }
        Ok((list || link.is_current()).then_some(()))
    })
}

fn revision(state: NameState) -> String {
    let Some(head) = state.head else {
        return "new".into();
    };
    let meta = state.meta.map_or_else(|| "-".into(), |m| m.to_string());
    format!("{head}:{meta}")
}

fn stale(name: &ca::Name, state: NameState) -> String {
    format!(
        "stale base for `{name}`. Current revision: {}",
        revision(state)
    )
}

fn print_list(remote: &Synced, mut out: impl Write) -> io::Result<()> {
    for (name, &head) in &remote.heads {
        if name.segments().iter().any(|s| s.contains(char::is_control)) {
            return Err(io::Error::other(
                "cannot list a name with control characters",
            ));
        }
        let state = NameState {
            head: Some(head),
            meta: remote.metas.get(name).copied(),
        };
        writeln!(out, "{name}\t{}", revision(state))?;
    }
    Ok(())
}

/// Follow the stored graph addresses, including old pins. A name with
/// several addresses has no unambiguous default for a reference by name.
fn pins(
    registry: &ca::Registry,
    name: &ca::Name,
) -> Result<BTreeMap<ca::Name, Option<ca::GraphAddr>>, String> {
    let root = registry
        .named_commit(name)
        .ok_or_else(|| format!("no graph named `{name}`"))?;
    let mut pins = BTreeMap::new();
    let mut visited = HashSet::new();
    let mut pending = vec![(name.clone(), root.graph)];
    while let Some((name, addr)) = pending.pop() {
        let pin = pins.entry(name.clone()).or_insert(Some(addr));
        if *pin != Some(addr) {
            *pin = None;
        }
        if visited.insert(addr) {
            let graph = registry
                .graph(&addr)
                .ok_or_else(|| format!("missing graph for `{name}`"))?;
            pending.extend(gantz_edit::resync::named_refs(graph).map(|(n, ga, _)| (n, ga)));
        }
    }
    Ok(pins)
}

fn snapshot(registry: &ca::Registry, name: &ca::Name) -> Result<ca::Registry, String> {
    let mut snapshot = ca::Registry::default();
    for (name, addr) in pins(registry, name)? {
        let addr =
            addr.ok_or_else(|| format!("cannot export two versions of `{name}` under one name"))?;
        let graph = registry
            .graph(&addr)
            .ok_or_else(|| format!("missing graph for `{name}`"))?;
        let tip = snapshot.commit_graph_to_name(Duration::ZERO, addr, || graph.clone(), &name);
        if registry
            .named_commit(&name)
            .is_some_and(|c| c.graph == addr)
        {
            if let Some(view) = registry
                .head(&name)
                .and_then(|h| section::view(registry, &h))
            {
                section::seed_view(&mut snapshot, tip, &view);
            }
            if let Some(text) = section::description(registry, &name) {
                section::set_description(&mut snapshot, name, text);
            }
        }
    }
    Ok(snapshot)
}

fn prepare_push(
    mut registry: ca::Registry,
    name: &ca::Name,
    base: &str,
    bytes: &[u8],
    bases: ca::Registry,
    renames: &[(ca::Name, ca::Name)],
    codec: &DataCodec,
) -> Result<Push, String> {
    let state = store::name_state(&registry, name);
    if revision(state) != base {
        return Err(stale(name, state));
    }
    let timestamp = registry
        .named_commit(name)
        .map_or_else(now, |c| ca::sync::monotonic_timestamp(now(), c.timestamp));
    let names = bases.heads().map(|(n, head)| (n.clone(), head)).collect();
    let mut seed = gantz_edit::base::seed_graph_addrs(&names, renames, &bases);
    if state.head.is_some() {
        for (dependency, pin) in pins(&registry, name)? {
            let key = dependency.to_string();
            if let Some(addr) = pin {
                seed.insert(key, addr);
            } else {
                // Even a base graph or an alias would silently pick a version.
                seed.remove(&key);
            }
        }
    }
    let parsed = export::parse_export_seeded_at(bytes, timestamp, &seed, codec)
        .map_err(|e| crate::cmd::parse_diagnostic("stdin", &e))?;
    let source = parsed
        .head(name)
        .ok_or_else(|| format!("stdin does not define `{name}`"))?;
    let commit = parsed
        .commits()
        .get(&source)
        .ok_or_else(|| format!("missing graph for `{name}`"))?;
    // Import graph data only. Never merge the input heads, sections or history.
    let mut pending = vec![commit.graph];
    while let Some(addr) = pending.pop() {
        if registry.graph(&addr).is_some() {
            continue;
        }
        let graph = parsed
            .graph(&addr)
            .or_else(|| bases.graph(&addr))
            .ok_or_else(|| format!("missing dependency `{addr}`"))?;
        pending.extend(ca::data_graph_out(graph).graphs);
        registry.add_graph(graph.clone());
    }
    let tip = registry.add_commit(ca::Commit::new(timestamp, state.head, commit.graph));
    let view = section::view(&parsed, &source).or_else(|| {
        let head = state.head?;
        let previous = section::view(&registry, &head)?;
        let matching = ca::diff::matching(&registry, head, tip)?;
        let count = registry.graph(&commit.graph)?.node_count();
        Some(gantz_edit::view::carry_layout(&previous, &matching, count))
    });
    if let Some(view) = view {
        section::seed_view(&mut registry, tip, &view);
    }
    if let Some(description) = section::description(&parsed, name) {
        section::set_description(&mut registry, name.clone(), description);
    }
    let objects = store::closure(&registry, &[tip], state.head.as_slice());
    let meta = MetaChange {
        base: state.meta,
        entries: store::name_meta(&registry, name),
    };
    Ok(Push {
        name: name.clone(),
        base: state.head,
        tip: Some(tip),
        objects,
        meta: Some(meta),
    })
}

fn send_push(handle: &Handle, vault: VaultId, push: Push) -> Result<NameState, String> {
    let expected = NameState {
        head: push.tip,
        meta: push
            .meta
            .as_ref()
            .and_then(|m| store::meta_digest(&m.entries)),
    };
    let target = push.name.clone();
    handle
        .cmds
        .try_send(Command::Push { vault, push })
        .map_err(|_| "the collab runtime stopped")?;
    wait(handle, || {
        while let Ok(event) = handle.events.try_recv() {
            // The watch and the push use separate streams. Only the reply
            // to this push tells us whether the vault accepted it.
            if let Event::Pushed {
                vault: id,
                name,
                tip,
                result,
            } = event
                && id == vault
                && name == target
                && tip == expected.head
            {
                let state = result?;
                if state != expected {
                    return Err(stale(&name, state));
                }
                return Ok(Some(state));
            }
        }
        Ok(None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gantz_collab::SessionId;
    use gantz_egui::node::{NodeCodec, kind};

    fn codec() -> NodeCodec {
        NodeCodec::new(
            gantz_format::Sugars::default().with(gantz_format::CoreSugar),
            [
                kind::<gantz_core::node::Expr>(),
                kind::<gantz_edit::NamedRef>(),
            ],
        )
    }

    fn parse(bytes: &[u8]) -> ca::Registry {
        export::parse_export_at(bytes, Duration::ZERO, codec().data()).unwrap()
    }

    #[test]
    fn only_id_creates_a_key_and_never_overwrites_one() {
        let path = std::env::temp_dir().join(format!("gantz-client-{}", SessionId::generate()));
        assert!(identity(&path, false).is_err());
        let peer = identity(&path, true).unwrap().peer_id();
        assert_eq!(identity(&path, true).unwrap().peer_id(), peer);
        assert_eq!(identity(&path, false).unwrap().peer_id(), peer);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&path, b"bad key").unwrap();
        assert!(identity(&path, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"bad key");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn checkout_keeps_the_pinned_closure_without_requiring_dependency_heads() {
        let mut reg = parse(
            b"(graph root (r (ref inner #:sync)))
            (graph inner (r (ref leaf))) (graph leaf (n (expr 1))) (graph other)",
        );
        let name = ca::Name::root("root");
        reg.remove_head(&ca::Name::root("inner"));
        reg.remove_head(&ca::Name::root("leaf"));
        let exported = snapshot(&reg, &name).unwrap();
        let text = gantz_edit::format::to_string_named(&exported, codec().data()).unwrap();
        let restored = parse(text.as_bytes());
        assert_eq!(restored.heads().count(), 3);
        assert_eq!(
            restored.named_commit(&name).unwrap().graph,
            reg.named_commit(&name).unwrap().graph
        );
        assert!(restored.head(&ca::Name::root("other")).is_none());
    }

    #[test]
    fn a_push_can_replace_conflicting_pins_but_must_not_guess_between_them() {
        let mut registry = parse(b"(graph left (a (ref tone))) (graph tone (n (expr 1)))");
        let left = registry
            .named_commit(&ca::Name::root("left"))
            .unwrap()
            .graph;
        let root = ca::Name::root("root");
        registry.merge(
            export::parse_export_seeded_at(
                b"(graph root (a (ref left)) (b (ref tone))) (graph tone (n (expr 2)))",
                Duration::ZERO,
                &BTreeMap::from([("left".into(), left)]),
                codec().data(),
            )
            .unwrap(),
        );
        assert!(
            snapshot(&registry, &root)
                .err()
                .unwrap()
                .contains("two versions of `tone`")
        );
        let base = revision(store::name_state(&registry, &root));
        let prepare = |bytes: &[u8]| {
            prepare_push(
                registry.clone(),
                &root,
                &base,
                bytes,
                parse(b"(graph tone (n (expr 3)))"),
                &[],
                codec().data(),
            )
        };
        let err = prepare(b"(graph root (a (ref tone)))").unwrap_err();
        assert!(err.contains("missing dependency `tone`"), "{err}");
        let kept = prepare(b"(graph root (a (ref left)))").unwrap();
        assert!(kept.tip.is_some());
        let src = b"(graph root (a (ref tone))) (graph tone (n (expr 4)))";
        let replacement = prepare(src).unwrap();
        assert!(matches!(
            sync::serve_push(&mut registry, SessionId::generate(), replacement),
            sync::PushOutcome::Accepted(_)
        ));
        let after = snapshot(&registry, &root).unwrap();
        assert_eq!(
            after.named_commit(&root).unwrap().graph,
            parse(src).named_commit(&root).unwrap().graph
        );
    }

    #[test]
    fn push_creates_just_the_target_and_carries_base_dependencies() {
        let name = ca::Name::root("root");
        let mut reg = ca::Registry::default();
        let bases = parse(b"(graph base (n (expr 1)))");
        let src = b"(graph root (r (ref old-base))) (graph extra (n (expr 2)))";
        let push = prepare_push(
            reg.clone(),
            &name,
            "new",
            src,
            bases,
            &[(ca::Name::root("old-base"), ca::Name::root("base"))],
            codec().data(),
        )
        .unwrap();
        assert_eq!(push.base, None);
        assert!(push.tip.is_some());
        assert!(matches!(
            sync::serve_push(&mut reg, SessionId::generate(), push),
            sync::PushOutcome::Accepted(_)
        ));
        assert_eq!(reg.heads().count(), 1);
        assert_eq!(reg.commits().len(), 1);
        assert_eq!(reg.graphs().len(), 2);
        assert!(
            snapshot(&reg, &name)
                .unwrap()
                .head(&ca::Name::root("old-base"))
                .is_some()
        );
    }

    #[test]
    fn push_waits_for_its_own_reply_and_never_retries() {
        let vault = SessionId::generate();
        let name = ca::Name::root("root");
        let push = prepare_push(
            ca::Registry::default(),
            &name,
            "new",
            b"(graph root)",
            ca::Registry::default(),
            &[],
            codec().data(),
        )
        .unwrap();
        let (cmds, sent) = async_channel::unbounded();
        let (replies, events) = async_channel::unbounded();
        let handle = Handle { cmds, events };
        let accepted = NameState {
            head: push.tip,
            meta: None,
        };
        for result in [
            Ok(accepted),
            Ok(NameState::default()),
            Err("push denied".into()),
        ] {
            replies
                .try_send(Event::LinkDown {
                    vault,
                    error: "watch closed".into(),
                })
                .unwrap();
            replies
                .try_send(Event::LinkDenied {
                    vault,
                    reason: "watch denied".into(),
                })
                .unwrap();
            replies
                .try_send(Event::Pushed {
                    vault,
                    name: name.clone(),
                    tip: push.tip,
                    result: result.clone(),
                })
                .unwrap();
            let outcome = send_push(&handle, vault, push.clone());
            match result {
                Ok(state) if state == accepted => assert_eq!(outcome, Ok(accepted)),
                Ok(_) => assert!(outcome.unwrap_err().contains("stale")),
                Err(e) => assert_eq!(outcome, Err(e)),
            }
            assert!(matches!(sent.try_recv(), Ok(Command::Push { .. })));
            assert!(sent.is_empty());
        }
    }

    #[test]
    fn push_keeps_layout_and_checks_metadata_even_when_the_file_omits_it() {
        let name = ca::Name::root("root");
        let vault = SessionId::generate();
        let mut reg = parse(
            br#"(graph root (n (expr 1))) (layout root (n 10 20)) (descriptions (root "old"))"#,
        );
        let state = store::name_state(&reg, &name);
        let base = revision(state);
        let remote = Synced {
            heads: [(name.clone(), state.head.unwrap())].into(),
            metas: [(name.clone(), state.meta.unwrap())].into(),
        };
        let mut list = Vec::new();
        print_list(&remote, &mut list).unwrap();
        assert_eq!(String::from_utf8(list).unwrap(), format!("root\t{base}\n"));
        assert_eq!(base.len(), 64 + 1 + 64);
        let prepare = |base: &str, bytes: &[u8]| {
            prepare_push(
                reg.clone(),
                &name,
                base,
                bytes,
                ca::Registry::default(),
                &[],
                codec().data(),
            )
        };
        let src = b"(graph root (n (expr 2)))";
        assert!(prepare("new", src).is_err());
        assert!(prepare(&base, b"(graph other)").is_err());
        let stale = prepare(&base, src).unwrap();
        let edited = prepare(
            &base,
            br#"(graph root (n (expr 2))) (descriptions (root "edited"))"#,
        )
        .unwrap();
        let mut changed = reg.clone();
        section::set_description(&mut changed, name.clone(), "concurrent".into());
        assert!(matches!(
            sync::serve_push(&mut changed, vault, stale.clone()),
            sync::PushOutcome::Stale(_)
        ));
        assert!(matches!(
            sync::serve_push(&mut reg, vault, stale),
            sync::PushOutcome::Accepted(_)
        ));
        let tip = reg.head(&name).unwrap();
        assert_eq!(reg.commits()[&tip].parent, state.head);
        assert_eq!(section::description(&reg, &name).as_deref(), Some("old"));
        let layout = section::view(&reg, &state.head.unwrap()).unwrap();
        assert_eq!(section::view(&reg, &tip), Some(layout));
        section::set_description(&mut changed, name.clone(), "old".into());
        assert!(matches!(
            sync::serve_push(&mut changed, vault, edited),
            sync::PushOutcome::Accepted(_)
        ));
        assert_eq!(
            section::description(&changed, &name).as_deref(),
            Some("edited")
        );
    }
}
