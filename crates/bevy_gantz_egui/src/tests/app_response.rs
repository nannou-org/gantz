//! The actions the `Gantz` widget emits for the app arrive as payloads, and
//! the plugin's dispatchers and observers apply them.

use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::world::CommandQueue;
use bevy_gantz::{Registry, head, timestamp};
use gantz_ca::{DataGraph, Head, Name};
use gantz_egui::{DynResponse, ResponseData};
use std::any::TypeId;

/// A headless app with the GUI plugin. Dispatch triggers observers at once,
/// so the tests never run the GUI schedule.
fn app() -> App {
    let mut app = super::test_app(|| {});
    app.add_plugins(crate::GantzEguiPlugin::default());
    app
}

/// Dispatch `payload` as the `update` system does after a GUI pass.
fn dispatch<T: ResponseData>(app: &mut App, payload: T) {
    let world = app.world_mut();
    let dispatchers = &world.resource::<crate::ResponseDispatchers>().0;
    let dispatch = dispatchers[&TypeId::of::<T>()];
    let mut queue = CommandQueue::default();
    let mut cmds = Commands::new(&mut queue, world);
    dispatch(None, DynResponse::new(payload), &mut cmds);
    queue.apply(world);
}

fn registered<T: 'static>(app: &App) -> bool {
    let dispatchers = &app.world().resource::<crate::ResponseDispatchers>().0;
    dispatchers.contains_key(&TypeId::of::<T>())
}

/// Commit an empty graph to `name`.
fn commit_named(app: &mut App, name: &Name) -> gantz_ca::CommitAddr {
    let graph = DataGraph::default();
    let ga = gantz_ca::graph_addr(&graph);
    let mut registry = app.world_mut().resource_mut::<Registry>();
    let commit = registry.commit_graph(timestamp(), None, ga, move || graph);
    registry.set_head(name.clone(), commit);
    commit
}

fn open_heads(app: &mut App) -> Vec<Head> {
    let world = app.world_mut();
    let mut q = world.query_filtered::<&head::HeadRef, With<head::OpenHead>>();
    q.iter(world).map(|h| (**h).clone()).collect()
}

#[test]
fn every_widget_action_has_a_dispatcher() {
    let app = app();
    assert!(registered::<gantz_egui::OpenHead>(&app));
    assert!(registered::<gantz_egui::ReplaceHead>(&app));
    assert!(registered::<gantz_egui::CloseHead>(&app));
    assert!(registered::<gantz_egui::NewGraph>(&app));
    assert!(registered::<gantz_egui::BranchHead>(&app));
    assert!(registered::<gantz_egui::RemoveName>(&app));
    assert!(registered::<gantz_egui::Import>(&app));
    assert!(registered::<gantz_egui::widget::gantz::FileDrop>(&app));
    assert!(registered::<gantz_egui::SetDescription>(&app));
    assert!(registered::<gantz_egui::SetDemo>(&app));
    assert!(registered::<gantz_egui::SetBaseSource>(&app));
    assert!(registered::<gantz_egui::ResetBaseGraph>(&app));
    assert!(registered::<gantz_egui::ResetAllDemos>(&app));
    assert!(registered::<gantz_core::compile::Config>(&app));
    assert!(registered::<gantz_egui::ValidateChangeTracking>(&app));
}

#[test]
fn a_named_graph_takes_a_description_and_a_demo() {
    let mut app = app();
    let jam: Name = "jam".parse().unwrap();
    commit_named(&mut app, &jam);
    let description = "a jam".to_string();
    dispatch(
        &mut app,
        gantz_egui::SetDescription {
            name: jam.clone(),
            description,
        },
    );
    let demo = Some("demo-jam".to_string());
    dispatch(
        &mut app,
        gantz_egui::SetDemo {
            name: jam.clone(),
            demo,
        },
    );

    let registry = app.world().resource::<Registry>();
    let described = gantz_edit::section::description(registry, &jam);
    assert_eq!(described.as_deref(), Some("a jam"));
    let demo = gantz_edit::section::demo(registry, &jam);
    assert_eq!(demo.as_deref(), Some("demo-jam"));

    dispatch(
        &mut app,
        gantz_egui::SetDemo {
            name: jam.clone(),
            demo: None,
        },
    );
    let registry = app.world().resource::<Registry>();
    assert_eq!(gantz_edit::section::demo(registry, &jam), None);
}

/// A removed name's open head stays open on the name's last commit.
#[test]
fn removing_a_name_keeps_its_open_head() {
    let mut app = app();
    let jam: Name = "jam".parse().unwrap();
    let commit = commit_named(&mut app, &jam);
    let world = app.world_mut();
    world.trigger(head::OpenEvent(Head::Branch(jam.clone())));
    world.flush();
    assert_eq!(open_heads(&mut app), vec![Head::Branch(jam.clone())]);

    dispatch(&mut app, gantz_egui::RemoveName(jam.clone()));
    assert_eq!(open_heads(&mut app), vec![Head::Commit(commit)]);
    assert_eq!(app.world().resource::<Registry>().head(&jam), None);
}

#[test]
fn a_new_graph_opens_with_its_graph_cached() {
    let mut app = app();
    assert!(open_heads(&mut app).is_empty());
    dispatch(&mut app, gantz_egui::NewGraph);
    let heads = open_heads(&mut app);
    assert_eq!(heads.len(), 1);
    let world = app.world();
    let commit = world.resource::<Registry>().head_commit(&heads[0]).unwrap();
    assert!(
        world
            .resource::<crate::GraphCache>()
            .get(&commit.graph)
            .is_some()
    );
}

#[test]
fn settings_changes_reach_their_resources() {
    let mut app = app();
    let config = gantz_core::compile::Config {
        validate_ir: false,
        ..Default::default()
    };
    dispatch(&mut app, config);
    let applied = app.world().resource::<bevy_gantz::CompileConfig>().0;
    assert_eq!(applied, config);

    dispatch(&mut app, gantz_egui::ValidateChangeTracking(false));
    assert!(!app.world().resource::<bevy_gantz::ValidateCommitted>().0);
    dispatch(&mut app, gantz_egui::ValidateChangeTracking(true));
    assert!(app.world().resource::<bevy_gantz::ValidateCommitted>().0);
}

#[test]
fn clicking_a_graph_popout_changes_focus_for_the_next_pane() {
    // Click both the empty graph hint and the uncovered scene below it.
    for offset in [240.0, 320.0] {
        check_popout_focus(bevy_egui::egui::pos2(offset, offset));
    }
}

fn check_popout_focus(pos: bevy_egui::egui::Pos2) {
    use crate::RegisterResponseExt;
    use bevy_ecs::system::RunSystemOnce;
    use bevy_egui::egui;
    use gantz_egui::widget::{ExtPane, ExtPaneCtx, Pane};

    struct Probe(&'static str);

    #[derive(Default, Resource)]
    struct Seen(Vec<(Entity, &'static str)>);

    impl ExtPane for Probe {
        fn key(&self) -> &str {
            self.0
        }

        fn title(&self) -> &str {
            self.0
        }

        fn ui(&mut self, _: ExtPaneCtx, _: &mut egui::Ui) -> gantz_egui::Responses {
            let mut responses = gantz_egui::Responses::default();
            responses.push(None, self.0);
            responses
        }
    }

    let mut app = app();
    app.init_resource::<Seen>()
        .register_head_response::<&'static str>()
        .add_observer(
            |event: On<crate::ForHead<&'static str>>, mut seen: ResMut<Seen>| {
                seen.0.push((event.head, event.data));
            },
        );
    for (key, graph) in [("before", "left"), ("after", "right")] {
        let name = graph.parse().unwrap();
        commit_named(&mut app, &name);
        let world = app.world_mut();
        world.trigger(head::OpenEvent(Head::Branch(name)));
        world.flush();
        world
            .resource_mut::<crate::ExtPanes>()
            .0
            .push(Box::new(Probe(key)));
    }
    super::refresh_app_cache(&mut app);
    let world = app.world_mut();
    let left = world.resource::<head::HeadTabOrder>()[0];
    let right = world.resource::<head::HeadTabOrder>()[1];
    assert_eq!(world.resource::<head::FocusedHead>().0, Some(right));
    world
        .non_send_mut::<head::HeadVms>()
        .0
        .insert(left, steel::steel_vm::engine::Engine::new_base());
    let pane = world
        .resource_mut::<crate::GuiState>()
        .graphs
        .open_pane(Head::Branch("left".parse().unwrap()));
    world.clear_trackers();
    world
        .run_system_once(move |mut pass: crate::gui::GuiPass| {
            let graph = egui::Context::default();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            let begin = |event| {
                graph.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_max(
                        egui::Pos2::ZERO,
                        egui::pos2(480.0, 480.0),
                    )),
                    events: vec![event],
                    ..Default::default()
                })
            };
            let window = (graph.clone(), Some(Pane::Graph(pane)));
            for event in [egui::Event::PointerMoved(pos), button(true)] {
                begin(event);
                crate::gui::render_windows(&mut pass, [window.clone()]);
                let _ = graph.end_pass();
            }
            // The probes report the focused head on either side of the click.
            begin(button(false));
            let [before, after] = ["before", "after"].map(|key| {
                let ctx = egui::Context::default();
                ctx.begin_pass(Default::default());
                (ctx, Some(Pane::Ext(key.into())))
            });
            let windows = [before, window, after];
            crate::gui::render_windows(&mut pass, windows.clone());
            for (ctx, _) in windows {
                let _ = ctx.end_pass();
            }
        })
        .unwrap();
    assert_eq!(world.resource::<head::FocusedHead>().0, Some(left));
    assert_eq!(
        world.resource::<Seen>().0,
        [(right, "before"), (left, "after")]
    );
    assert!(!world.is_resource_changed::<crate::GraphCache>());
}

#[test]
fn breadcrumb_navigation_uses_the_emitting_tab() {
    let mut app = app();
    let [parent, child, other] = ["parent", "parent:child", "other"].map(|s| {
        let name = s.parse().unwrap();
        commit_named(&mut app, &name);
        Head::Branch(name)
    });
    let world = app.world_mut();
    for head in [child, other.clone()] {
        world.trigger(head::OpenEvent(head));
        world.flush();
    }
    let source = world.resource::<head::HeadTabOrder>()[0];
    let focused = world.resource::<head::HeadTabOrder>()[1];
    assert_eq!(world.resource::<head::FocusedHead>().0, Some(focused));
    let mut queue = CommandQueue::default();
    crate::dispatch_replace_head(
        Some(source),
        DynResponse::new(gantz_egui::ReplaceHead(parent.clone())),
        &mut Commands::new(&mut queue, world),
    );
    queue.apply(world);
    assert_eq!(world.get::<head::HeadRef>(source).unwrap().0, parent);
    assert_eq!(world.get::<head::HeadRef>(focused).unwrap().0, other);
    assert_eq!(world.resource::<head::FocusedHead>().0, Some(source));
}
