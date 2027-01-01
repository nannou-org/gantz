//! End-to-end share, join and fetch between two runtimes in one process.
//!
//! Binds real sockets and may touch iroh's discovery and relay
//! infrastructure, so it is ignored by default. Run manually with
//! `cargo test -p gantz_collab -- --ignored`.

use gantz_ca::{
    BlobLiveness, Commit, DataGraph, Datum, Key, Liveness, MergePolicy, Name, NodeData,
    SectionEntry, Value, blob_addr, commit_addr,
};
use gantz_collab::{
    Access, Command, Event, Handle, Identity, Object, ObjectRef, PeerId, Role, Session,
    SessionEntry, SessionId, SessionRegistry, SessionTicket, Want, store,
};
use std::time::{Duration, Instant};

/// Wait for an event matching `pred`, panicking after a generous deadline.
fn wait_for<T>(handle: &Handle, mut pred: impl FnMut(Event) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match handle.events.try_recv() {
            Ok(event) => {
                if let Some(t) = pred(event) {
                    return t;
                }
            }
            Err(async_channel::TryRecvError::Empty) => {
                assert!(Instant::now() < deadline, "timed out waiting for event");
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(async_channel::TryRecvError::Closed) => panic!("runtime closed its events"),
        }
    }
}

#[test]
#[ignore = "binds real sockets"]
fn share_join_and_fetch_between_two_runtimes() {
    let session_id = SessionId::generate();
    let mut graph = DataGraph::default();
    graph.add_node(NodeData::new("test", Datum::Map(vec![])));
    let graph_ca = gantz_ca::graph_addr(&graph);
    let graph_blob = gantz_collab::proto::encode_graph(&graph);
    let commit = Commit::new(Duration::from_secs(1), None, graph_ca);
    let tip = commit_addr(&commit);
    let jam: Name = "jam".parse().unwrap();
    // A stored scene view for the tip and an audio-buffer blob, fed over the
    // `Command::Update` path rather than the initial store.
    let view = Value::Datum(Datum::Map(vec![("zoom".to_string(), Datum::F64(1.5))]));
    let view_object = Object::Section {
        id: "egui.view".to_string(),
        policy: MergePolicy::KeepExisting,
        liveness: Liveness::WithCommit,
        key: Key::Commit(tip),
        value: gantz_collab::proto::encode_value(&view),
    };
    let pcm = b"pcm".to_vec();
    let pcm_addr = blob_addr(&pcm);
    let pcm_object = Object::Blob {
        section: "dsp.buffer".to_string(),
        liveness: BlobLiveness::ContentReferenced,
        addr: pcm_addr,
        bytes: pcm.clone(),
    };

    // The host runtime serves one session with a single-commit store.
    let host = gantz_collab::spawn(Identity::generate(), local("share-join"));
    let host_peer = wait_for(&host, |e| match e {
        Event::Ready { peer } => Some(peer),
        _ => None,
    });
    let mut served = SessionRegistry::default();
    store::merge(
        &mut served,
        [(jam.clone(), tip)],
        [(tip, commit.clone())],
        [(graph_ca, graph.clone())],
        [],
        [],
    )
    .unwrap();
    host.cmds
        .send_blocking(Command::Register(SessionEntry {
            session: Session {
                id: session_id,
                branch: "jam".to_string(),
                access: Access::Public,
                resolutions: Default::default(),
                role: Role::Host,
            },
            store: served,
        }))
        .unwrap();
    // Mid-session content. The view and blob arrive as an update, not as
    // part of the registered store. Commands apply in send order, so both
    // are served before the ticket below can exist.
    host.cmds
        .send_blocking(Command::Update {
            session: session_id,
            heads: vec![],
            removed: vec![],
            commits: vec![],
            graphs: vec![],
            sections: vec![SectionEntry {
                id: "egui.view".to_string(),
                policy: MergePolicy::KeepExisting,
                liveness: Liveness::WithCommit,
                key: Key::Commit(tip),
                value: view.clone(),
            }],
            blobs: vec![(
                "dsp.buffer".to_string(),
                BlobLiveness::ContentReferenced,
                pcm_addr,
                pcm.clone().into(),
            )],
        })
        .unwrap();
    host.cmds.send_blocking(Command::Share(session_id)).unwrap();
    let ticket = wait_for(&host, |e| match e {
        Event::TicketReady { ticket, .. } => Some(ticket),
        _ => None,
    });
    let ticket: SessionTicket = ticket.parse().unwrap();
    assert_eq!(ticket.name, "jam");
    assert_eq!(PeerId(*ticket.hosts[0].id.as_bytes()), host_peer);

    // The guest joins from the ticket and receives the snapshot.
    let guest = gantz_collab::spawn(Identity::generate(), local("share-join"));
    wait_for(&guest, |e| match e {
        Event::Ready { .. } => Some(()),
        _ => None,
    });
    guest
        .cmds
        .send_blocking(Command::Register(SessionEntry {
            session: Session {
                id: session_id,
                branch: ticket.name.clone(),
                access: ticket.access.clone(),
                resolutions: ticket.resolutions,
                role: Role::Guest,
            },
            store: SessionRegistry::default(),
        }))
        .unwrap();
    guest.cmds.send_blocking(Command::Join(ticket)).unwrap();
    let (heads, objects) = wait_for(&guest, |e| match e {
        Event::Joined { heads, objects, .. } => Some((heads, objects)),
        Event::Error { message, .. } => panic!("join failed: {message}"),
        _ => None,
    });
    assert_eq!(heads, vec![(jam.clone(), tip)]);
    // Snapshot order is commits, graphs, blobs, then non-head section entries.
    assert_eq!(
        objects.objects,
        vec![
            Object::Commit(tip, commit.clone().into()),
            Object::Graph(graph_ca, graph_blob.clone()),
            pcm_object.clone(),
            view_object.clone(),
        ]
    );

    guest
        .cmds
        .send_blocking(Command::FetchHeads {
            session: session_id,
            from: host_peer,
        })
        .unwrap();
    let pulled = wait_for(&guest, |e| match e {
        Event::Heads {
            session,
            from,
            result,
        } => {
            assert_eq!((session, from), (session_id, host_peer));
            Some(result.unwrap())
        }
        _ => None,
    });
    assert_eq!(pulled, heads);

    // A targeted fetch over the request plane returns the same objects. The
    // wanted commit's stored view piggybacks on the commit.
    guest
        .cmds
        .send_blocking(Command::Fetch {
            session: session_id,
            from: host_peer,
            want: Want {
                refs: vec![
                    ObjectRef::Commit(tip),
                    ObjectRef::Graph(graph_ca),
                    ObjectRef::Blob {
                        section: "dsp.buffer".to_string(),
                        addr: pcm_addr,
                    },
                ],
            },
        })
        .unwrap();
    let fetched = wait_for(&guest, |e| match e {
        Event::Objects { objects, from, .. } => {
            assert_eq!(from, host_peer);
            Some(objects)
        }
        Event::Error { message, .. } => panic!("fetch failed: {message}"),
        _ => None,
    });
    assert_eq!(
        fetched.objects,
        vec![
            Object::Commit(tip, commit.into()),
            view_object,
            Object::Graph(graph_ca, graph_blob),
            pcm_object,
        ]
    );
}

#[test]
#[ignore = "binds real sockets and may touch n0 discovery infrastructure"]
fn restricted_sessions_deny_unlisted_peers() {
    let session_id = SessionId::generate();
    let host = gantz_collab::spawn(Identity::generate(), Default::default());
    wait_for(&host, |e| match e {
        Event::Ready { .. } => Some(()),
        _ => None,
    });
    host.cmds
        .send_blocking(Command::Register(SessionEntry {
            session: Session {
                id: session_id,
                branch: "private".to_string(),
                // An empty allowlist, so nobody may join.
                access: Access::Restricted(Default::default()),
                resolutions: Default::default(),
                role: Role::Host,
            },
            store: SessionRegistry::default(),
        }))
        .unwrap();
    host.cmds.send_blocking(Command::Share(session_id)).unwrap();
    let ticket = wait_for(&host, |e| match e {
        Event::TicketReady { ticket, .. } => Some(ticket),
        _ => None,
    });
    let ticket: SessionTicket = ticket.parse().unwrap();

    let guest = gantz_collab::spawn(Identity::generate(), Default::default());
    wait_for(&guest, |e| match e {
        Event::Ready { .. } => Some(()),
        _ => None,
    });
    guest.cmds.send_blocking(Command::Join(ticket)).unwrap();
    let message = wait_for(&guest, |e| match e {
        Event::Error { message, .. } => Some(message),
        Event::Joined { .. } => panic!("restricted join must be denied"),
        _ => None,
    });
    assert!(message.contains("denied"), "unexpected error: {message}");
}

/// Run peers locally without discovery or relays.
fn local(app: &str) -> gantz_collab::RuntimeConfig {
    gantz_collab::RuntimeConfig {
        infra: gantz_collab::Infra::Custom {
            relays: vec![],
            pkarr: None,
        },
        port: None,
        app: app.to_string(),
    }
}

#[test]
#[ignore = "binds real sockets"]
fn invalid_peer_fails_the_original_fetch() {
    let handle = gantz_collab::spawn(Identity::generate(), local("gantz"));
    let session = SessionId::generate();
    let from = PeerId([2; 32]);
    let want = Want {
        refs: vec![ObjectRef::Graph(
            gantz_ca::graph_addr(&DataGraph::default()),
        )],
    };
    handle
        .cmds
        .send_blocking(Command::Fetch {
            session,
            from,
            want: want.clone(),
        })
        .unwrap();
    let (id, peer, failed, error) = wait_for(&handle, |event| match event {
        Event::FetchFailed {
            session,
            from,
            want,
            error,
        } => Some((session, from, want, error)),
        Event::Error { message, .. } => panic!("unexpected error: {message}"),
        _ => None,
    });
    assert_eq!((id, peer, failed), (session, from, want));
    assert!(error.contains("invalid peer key"), "{error}");
}

#[test]
#[ignore = "binds real sockets"]
fn vaults_pair_link_push_fetch_and_notify() {
    use gantz_collab::{
        MetaChange, NameState, PairingSecret, Push, PushReply, VaultEntry, VaultTicket,
    };
    let vault_id = SessionId::generate();
    let pairing = PairingSecret::generate();
    let mut graph = DataGraph::default();
    graph.add_node(NodeData::new("test", Datum::Map(vec![])));
    let graph_ca = gantz_ca::graph_addr(&graph);
    let root = Commit::new(Duration::from_secs(1), None, graph_ca);
    let root_ca = commit_addr(&root);
    let jam: Name = "jam".parse().unwrap();

    // The vault holds one name.
    let vault = gantz_collab::spawn(Identity::generate(), local("gantz vault"));
    let vault_peer = wait_for(&vault, |e| match e {
        Event::Ready { peer } => Some(peer),
        _ => None,
    });
    let mut served = SessionRegistry::default();
    store::merge(
        &mut served,
        [(jam.clone(), root_ca)],
        [(root_ca, root.clone())],
        [(graph_ca, graph.clone())],
        [],
        [],
    )
    .unwrap();
    vault
        .cmds
        .send_blocking(Command::HostVault(VaultEntry {
            id: vault_id,
            access: Default::default(),
            policy: Default::default(),
            pairing,
            store: served,
        }))
        .unwrap();
    let ticket = wait_for(&vault, |e| match e {
        Event::VaultTicketReady { ticket, .. } => Some(ticket),
        _ => None,
    });
    let ticket: VaultTicket = ticket.parse().unwrap();
    assert_eq!(ticket.host_id(), vault_peer);

    // A device with the ticket pairs, links and sees the vault's heads.
    let device = gantz_collab::spawn(Identity::generate(), local("gantz device"));
    let device_peer = wait_for(&device, |e| match e {
        Event::Ready { peer } => Some(peer),
        _ => None,
    });
    device
        .cmds
        .send_blocking(Command::Link(ticket.clone()))
        .unwrap();
    // The vault sees the device's version, and the device the vault's.
    let (paired, device_app) = wait_for(&vault, |e| match e {
        Event::DeviceSeen {
            peer,
            app,
            paired: true,
            ..
        } => Some((peer, app)),
        _ => None,
    });
    assert_eq!(paired, device_peer);
    assert_eq!(device_app, "gantz device");
    let (heads, info) = wait_for(&device, |e| match e {
        Event::LinkUp { heads, info, .. } => Some((heads, info)),
        _ => None,
    });
    assert_eq!(heads, vec![(jam.clone(), root_ca)]);
    assert_eq!(info.app, "gantz vault");

    // The device fetches the whole history in one request.
    let want = Want {
        refs: vec![ObjectRef::Closure {
            tips: vec![root_ca],
            have: vec![],
        }],
    };
    device
        .cmds
        .send_blocking(Command::Fetch {
            session: vault_id,
            from: vault_peer,
            want: want.clone(),
        })
        .unwrap();
    let objects = wait_for(&device, |e| match e {
        Event::Objects { objects, .. } => Some(objects),
        _ => None,
    });
    assert!(
        objects
            .objects
            .contains(&Object::Commit(root_ca, root.clone().into()))
    );

    // A push with a description reaches the application, which accepts it
    // and notifies watchers.
    let tip = Commit::new(Duration::from_secs(2), Some(root_ca), graph_ca);
    let tip_ca = commit_addr(&tip);
    let description = Value::Datum(Datum::Str("a jam".to_string()));
    let entry = SectionEntry {
        id: "gantz.description".to_string(),
        policy: MergePolicy::KeepExisting,
        liveness: Liveness::WithName,
        key: Key::Name(jam.clone()),
        value: description.clone(),
    };
    let mut described = SessionRegistry::default();
    described.set_section_entry(entry.clone());
    let entries = store::name_meta(&described, &jam);
    let meta = store::meta_digest(&entries);
    let push = Push {
        name: jam.clone(),
        tip: Some(tip_ca),
        base: Some(root_ca),
        objects: gantz_collab::Objects {
            objects: vec![Object::Commit(tip_ca, tip.clone().into())],
        },
        meta: Some(MetaChange {
            base: None,
            entries,
        }),
    };
    device
        .cmds
        .send_blocking(Command::Push {
            vault: vault_id,
            push,
        })
        .unwrap();
    let (from, reply): (PeerId, PushReply) = wait_for(&vault, |e| match e {
        Event::PushRequest { from, reply, .. } => Some((from, reply)),
        _ => None,
    });
    assert_eq!(from, device_peer);
    vault
        .cmds
        .send_blocking(Command::UpdateVault {
            vault: vault_id,
            name: jam.clone(),
            head: Some(tip_ca),
            meta: Some(vec![entry]),
            commits: vec![(tip_ca, tip)],
            graphs: vec![],
            sections: vec![],
            blobs: vec![],
        })
        .unwrap();
    let state = NameState {
        head: Some(tip_ca),
        meta,
    };
    reply.send(state);
    // The change notice and the push answer travel on different streams, so
    // either may arrive first.
    let (mut result, mut changed) = (None, None);
    wait_for(&device, |e| {
        match e {
            Event::Pushed { result: r, .. } => result = Some(r),
            Event::LinkChanged { name, state, .. } => changed = Some((name, state)),
            _ => (),
        }
        (result.is_some() && changed.is_some()).then_some(())
    });
    assert_eq!(result, Some(Ok(state)));
    assert_eq!(changed, Some((jam.clone(), state)));

    // The device fetches the description by the name.
    let want = Want {
        refs: vec![ObjectRef::Meta(jam.clone())],
    };
    device
        .cmds
        .send_blocking(Command::Fetch {
            session: vault_id,
            from: vault_peer,
            want,
        })
        .unwrap();
    let objects = wait_for(&device, |e| match e {
        Event::Objects { objects, .. } => Some(objects),
        _ => None,
    });
    assert_eq!(store::meta_digest(&objects), meta);

    // A device with the wrong secret is refused.
    let stranger = gantz_collab::spawn(Identity::generate(), local("gantz stranger"));
    wait_for(&stranger, |e| match e {
        Event::Ready { .. } => Some(()),
        _ => None,
    });
    let forged = VaultTicket {
        pairing: PairingSecret::generate(),
        ..ticket
    };
    stranger.cmds.send_blocking(Command::Link(forged)).unwrap();
    let reason = wait_for(&stranger, |e| match e {
        Event::LinkDenied { reason, .. } => Some(reason),
        _ => None,
    });
    assert_eq!(reason, "access denied");
}

#[test]
#[ignore = "binds real sockets"]
fn revocation_and_expiry_close_idle_vault_watches() {
    use gantz_collab::{
        PairingSecret, VaultAccess, VaultEntry, VaultGrant, VaultPolicy, VaultTicket,
    };
    use std::time::SystemTime;

    let host = gantz_collab::spawn(Identity::generate(), local("vault"));
    let policy = VaultPolicy::default();
    host.cmds
        .send_blocking(Command::HostVault(VaultEntry {
            id: SessionId::generate(),
            access: Default::default(),
            policy: policy.clone(),
            pairing: PairingSecret::generate(),
            store: Default::default(),
        }))
        .unwrap();
    let locator = wait_for(&host, |e| match e {
        Event::VaultTicketReady { ticket, .. } => {
            Some(ticket.parse::<VaultTicket>().unwrap().locator())
        }
        _ => None,
    });
    let identity = Identity::generate();
    let peer = identity.peer_id();
    let reader = gantz_collab::spawn(identity, local("reader"));
    let read = VaultGrant {
        access: VaultAccess::Read,
        expires: None,
    };
    for expire in [false, true] {
        policy.set(peer, Some(read));
        reader
            .cmds
            .send_blocking(Command::Link(locator.clone()))
            .unwrap();
        wait_for(&reader, |e| match e {
            Event::LinkUp { .. } => Some(()),
            Event::LinkDenied { reason, .. } => panic!("reader refused: {reason}"),
            _ => None,
        });
        if expire {
            let end = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs() + 1;
            policy.set(
                peer,
                Some(VaultGrant {
                    expires: Some(end),
                    ..read
                }),
            );
        } else {
            policy.set(peer, None);
        }
        wait_for(&reader, |e| match e {
            Event::LinkDown { .. } => Some(()),
            _ => None,
        });
        wait_for(&reader, |e| match e {
            Event::LinkDenied { .. } => Some(()),
            Event::LinkUp { .. } => panic!("reader regained access"),
            _ => None,
        });
    }
}
