use super::*;
use crate::state::HeadsPull;
use web_time::Instant;

fn digest(session: SessionId, from: PeerId, tip: ca::CommitAddr) -> Event {
    Event::Gossip {
        session,
        from,
        msg: GossipMsg::Digest {
            origin: peer(99),
            seq: 1,
            n_names: 1,
            digest: proto::heads_digest([(&name("jam"), tip)]),
        },
    }
}

#[test]
fn missed_tip_recovers_through_an_authenticated_pull_without_echo() {
    let fake = fake();
    let mut sessions = Sessions::default();
    let mut registry = ca::Registry::default();
    let open = OpenHeads::default();
    let branch = name("jam");
    let (base, _) = commit(&mut registry, None, graph(&[1]), 1);
    registry.set_head(branch.clone(), base);
    registry.set_head(name("private"), base);
    let session = share(
        &mut sessions,
        &registry,
        &fake.handle,
        &branch,
        Access::Public,
    );
    fake.drain();
    let remote = graph(&[1, 2]);
    let child = Commit::new(Duration::from_secs(2), Some(base), ca::graph_addr(&remote));
    let tip = ca::commit_addr(&child);

    let from = peer(2);
    for _ in 0..2 {
        fake.deliver(
            &mut sessions,
            &mut registry,
            &open,
            digest(session, from, tip),
        );
    }
    assert!(
        matches!(fake.drain()[..], [Command::FetchHeads { session: id, from: p }] if (id, p) == (session, from))
    );
    let heads = |from| Event::Heads {
        session,
        from,
        result: Ok(vec![(name("private"), tip), (branch.clone(), tip)]),
    };
    fake.deliver(&mut sessions, &mut registry, &open, heads(peer(99)));
    assert!(fake.drain().is_empty(), "unsolicited response");
    fake.deliver(&mut sessions, &mut registry, &open, heads(from));
    let cmds = fake.drain();
    let [
        Command::Fetch {
            from: source, want, ..
        },
    ] = &cmds[..]
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(*source, from);
    let effects = fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        Event::Objects {
            session,
            from,
            want: want.clone(),
            objects: objects(&child, &remote),
        },
    );
    assert!(
        matches!(effects[..], [Effect::Moved { to, .. }, Effect::ResyncRefs { .. }] if to == tip)
    );
    assert_eq!(registry.head(&branch), Some(tip));
    assert_eq!(registry.head(&name("private")), Some(base));
    assert!(!sessions.dirty);

    // A different neighbour has no cooldown. Equal heads alone stop the pull.
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, peer(3), tip),
    );
    assert!(fake.drain().is_empty());
    sessions.sessions.get_mut(&session).unwrap().last_digest =
        Instant::now() - Duration::from_secs(60);
    for _ in 0..2 {
        assert!(announce(&mut sessions, &registry, &fake.handle, peer(1)).is_empty());
    }
    let cmds = fake.drain();
    let [
        Command::Update { heads, .. },
        Command::Broadcast { msg, .. },
    ] = &cmds[..]
    else {
        panic!("{cmds:?}")
    };
    assert_eq!(heads, &[(branch.clone(), tip)]);
    let expected = proto::heads_digest([(&branch, tip)]);
    assert!(
        matches!(msg, GossipMsg::Digest { origin, seq: 1, n_names: 1, digest }
        if *origin == peer(1) && *digest == expected)
    );
}

#[test]
fn failed_pull_waits_for_a_later_digest_and_ignores_late_replies() {
    let fake = fake();
    let mut sessions = Sessions::default();
    let mut registry = ca::Registry::default();
    let open = OpenHeads::default();
    let session = SessionId::generate();
    guest(&mut sessions, session, "jam");
    let from = peer(2);
    let (tip, _) = commit(&mut registry, None, graph(&[1]), 1);
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, from, tip),
    );
    assert!(matches!(fake.drain()[..], [Command::FetchHeads { .. }]));
    let failed = Event::Heads {
        session,
        from,
        result: Err("heads denied".to_string()),
    };
    let effects = fake.deliver(&mut sessions, &mut registry, &open, failed);
    assert!(matches!(effects[..], [Effect::Error { session: Some(id), .. }] if id == session));
    let reply = || Event::Heads {
        session,
        from,
        result: Ok(vec![(name("jam"), tip)]),
    };
    fake.deliver(&mut sessions, &mut registry, &open, reply());
    assert_eq!(registry.head(&name("jam")), None);
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, from, tip),
    );
    assert!(fake.drain().is_empty(), "no immediate retry");
    let state = sessions.sessions.get_mut(&session).unwrap();
    let Some(HeadsPull::Cooldown(at)) = state.pulls.get_mut(&from) else {
        panic!("expected cooldown")
    };
    *at = Instant::now() - Duration::from_secs(60);
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, from, tip),
    );
    assert!(matches!(fake.drain()[..], [Command::FetchHeads { .. }]));
    leave(&mut sessions, &fake.handle, session);
    fake.drain();
    fake.deliver(&mut sessions, &mut registry, &open, reply());
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, from, tip),
    );
    assert_eq!(registry.head(&name("jam")), None);
    assert!(fake.drain().is_empty());
}

#[test]
fn concurrent_pulls_are_bounded_per_session() {
    let fake = fake();
    let mut sessions = Sessions::default();
    let mut registry = ca::Registry::default();
    let session = SessionId::generate();
    guest(&mut sessions, session, "jam");
    let (tip, _) = commit(&mut registry, None, graph(&[1]), 1);
    for n in 0..32 {
        fake.events
            .send_blocking(digest(session, peer(n), tip))
            .unwrap();
    }
    poll(
        &mut sessions,
        &mut registry,
        &fake.handle,
        &OpenHeads::default(),
    );
    assert_eq!(fake.drain().len(), inbound::MAX_PULLS);
    assert_eq!(sessions.sessions[&session].pulls.len(), inbound::MAX_PULLS);
}

#[test]
fn pulls_respect_access_and_wait_for_the_snapshot() {
    let fake = fake();
    let mut sessions = Sessions::default();
    let mut registry = ca::Registry::default();
    let open = OpenHeads::default();
    let session = SessionId::generate();
    let mut ticket = ticket(session, "jam");
    let host = gantz_collab::Identity::generate().peer_id();
    ticket
        .hosts
        .push(iroh::EndpointId::from_bytes(&host.0).unwrap().into());
    ticket.access = Access::Restricted(Default::default());
    join_ticket(
        &mut sessions,
        &mut registry,
        &fake.handle,
        ticket,
        Duration::ZERO,
    )
    .unwrap();
    fake.drain();
    let g = graph(&[1]);
    let root = Commit::new(Duration::from_secs(1), None, ca::graph_addr(&g));
    let tip = ca::commit_addr(&root);
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, host, tip),
    );
    assert!(fake.drain().is_empty());
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        Event::Joined {
            session,
            heads: vec![(name("jam"), tip)],
            objects: objects(&root, &g),
        },
    );
    fake.drain();
    let (new, _) = commit(&mut registry, Some(tip), graph(&[2]), 2);
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, peer(2), new),
    );
    fake.deliver(
        &mut sessions,
        &mut registry,
        &open,
        digest(session, host, new),
    );
    assert!(matches!(fake.drain()[..], [Command::FetchHeads { from, .. }] if from == host));
}

#[test]
fn a_digest_does_not_leave_old_heads_in_the_served_list() {
    let fake = fake();
    let mut sessions = Sessions::default();
    let mut registry = ca::Registry::default();
    let (tip, _) = commit(&mut registry, None, graph(&[1]), 1);
    let branch = name("jam");
    registry.set_head(branch.clone(), tip);
    let session = share(
        &mut sessions,
        &registry,
        &fake.handle,
        &branch,
        Access::Public,
    );
    fake.drain();
    registry.remove_head(&branch);
    sessions.sessions.get_mut(&session).unwrap().last_digest =
        Instant::now() - Duration::from_secs(60);
    announce(&mut sessions, &registry, &fake.handle, peer(1));
    assert!(matches!(&fake.drain()[..], [
        Command::Update { removed, .. },
        Command::Broadcast { msg: GossipMsg::Digest { n_names: 0, .. }, .. }
    ] if removed == &[branch]));
}
