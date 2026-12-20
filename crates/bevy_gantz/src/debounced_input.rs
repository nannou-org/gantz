//! Provides a Bevy plugin for debounced event emission based on input activity.
//!
//! The plugin monitors input events and emits an event after a configurable
//! delay from the last input event. Use it for auto-saving, or for any other
//! behavior that should occur after a period of user inactivity.
//!
//! The plugin is generic over the [`DebouncedEvent`] it emits. Several
//! instances with distinct event types and delays can run side by side.

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyboardInput;
use bevy_input::prelude::*;
use bevy_time::prelude::*;
use bevy_window::WindowFocused;
use std::marker::PhantomData;

/// A plugin that emits a debounced event of type `E` based on input activity.
///
/// Key events (including repeats), mouse button changes and touches restart
/// the timer. Holding a mouse button delays emission until the drag ends.
/// Losing focus flushes pending input immediately.
///
/// Add one instance per debounce cadence. Each tracks its own timer.
///
/// ```ignore
/// app.add_plugins(DebouncedInputPlugin::<DebouncedInputEvent>::new(0.25))
///    .add_plugins(DebouncedInputPlugin::<SlowSave>::new(0.6));
/// ```
pub struct DebouncedInputPlugin<E = DebouncedInputEvent> {
    /// Seconds to wait after the last input before emitting the event.
    debounce_secs: f32,
    _marker: PhantomData<E>,
}

/// An event emitted by [`DebouncedInputPlugin`].
///
/// Implement this for a custom type to run an additional debounce at a
/// different delay.
pub trait DebouncedEvent: Message {
    /// Construct the event. `triggered_by_focus_loss` is `true` when the
    /// window lost focus before the timer expired.
    fn debounced(triggered_by_focus_loss: bool) -> Self;
}

/// The default [`DebouncedEvent`].
///
/// Emitted after the debounce delay, or immediately on window focus loss while
/// input is pending.
#[derive(Message, Default)]
pub struct DebouncedInputEvent {
    /// Whether this event was triggered by window focus loss.
    pub triggered_by_focus_loss: bool,
}

impl DebouncedEvent for DebouncedInputEvent {
    fn debounced(triggered_by_focus_loss: bool) -> Self {
        Self {
            triggered_by_focus_loss,
        }
    }
}

#[derive(Resource)]
struct DebouncedInputTimer<E: Send + Sync + 'static> {
    timer: Timer,
    has_pending_input: bool,
    _marker: PhantomData<E>,
}

impl<E> DebouncedInputPlugin<E> {
    /// Create the plugin, waiting `debounce_secs` after the last input before
    /// emitting `E`.
    pub fn new(debounce_secs: f32) -> Self {
        Self {
            debounce_secs,
            _marker: PhantomData,
        }
    }
}

impl<E: Send + Sync + 'static> DebouncedInputTimer<E> {
    fn new(secs: f32) -> Self {
        Self {
            timer: Timer::from_seconds(secs, TimerMode::Once),
            has_pending_input: false,
            _marker: PhantomData,
        }
    }
}

impl<E: DebouncedEvent> Plugin for DebouncedInputPlugin<E> {
    fn build(&self, app: &mut App) {
        app.add_message::<E>()
            .insert_resource(DebouncedInputTimer::<E>::new(self.debounce_secs))
            .add_systems(Update, debounce::<E>);
    }
}

fn debounce<E: DebouncedEvent>(
    time: Res<Time>,
    mut timer: ResMut<DebouncedInputTimer<E>>,
    mut keys: MessageReader<KeyboardInput>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut touch: MessageReader<TouchInput>,
    mut focus: MessageReader<WindowFocused>,
    mut msgs: MessageWriter<E>,
) {
    let key_event = keys.read().count() > 0;
    let touched = touch.read().count() > 0;
    let clicked = mouse.get_just_pressed().len() > 0 || mouse.get_just_released().len() > 0;
    let active = key_event || touched || clicked;
    if active {
        timer.timer.reset();
        timer.has_pending_input = true;
    }
    let lost_focus = focus.read().filter(|event| !event.focused).count() > 0;
    if !timer.has_pending_input {
        return;
    }
    if !lost_focus {
        if active || mouse.get_pressed().len() > 0 {
            return;
        }
        if !timer.timer.tick(time.delta()).just_finished() {
            return;
        }
    }
    msgs.write(E::debounced(lost_focus));
    timer.has_pending_input = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_input::{ButtonState, InputPlugin, mouse::MouseButtonInput};
    use std::time::Duration;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Time>()
            .add_message::<WindowFocused>()
            .add_plugins((
                InputPlugin,
                DebouncedInputPlugin::<DebouncedInputEvent>::new(0.25),
            ));
        app
    }

    fn button(app: &mut App, state: ButtonState) {
        app.world_mut().write_message(MouseButtonInput {
            button: MouseButton::Left,
            state,
            window: Entity::PLACEHOLDER,
        });
    }

    fn advance(app: &mut App, ms: u64) -> Vec<bool> {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(ms));
        app.update();
        app.world_mut()
            .resource_mut::<Messages<DebouncedInputEvent>>()
            .drain()
            .map(|e| e.triggered_by_focus_loss)
            .collect()
    }

    #[test]
    fn tap_within_one_frame_flushes_once() {
        for lose_focus in [false, true] {
            let mut app = app();
            button(&mut app, ButtonState::Pressed);
            button(&mut app, ButtonState::Released);
            assert!(advance(&mut app, 16).is_empty());
            if lose_focus {
                app.world_mut().write_message(WindowFocused {
                    window: Entity::PLACEHOLDER,
                    focused: false,
                });
            }
            assert_eq!(
                advance(&mut app, if lose_focus { 16 } else { 250 }),
                [lose_focus]
            );
            assert!(advance(&mut app, 300).is_empty());
        }
    }

    #[test]
    fn held_key_only_restarts_on_input() {
        let mut app = app();
        for repeat in [false, true] {
            app.world_mut().write_message(KeyboardInput {
                key_code: KeyCode::Enter,
                logical_key: bevy_input::keyboard::Key::Enter,
                state: ButtonState::Pressed,
                text: None,
                repeat,
                window: Entity::PLACEHOLDER,
            });
            assert!(advance(&mut app, 16).is_empty());
            assert!(advance(&mut app, 200).is_empty());
        }
        assert_eq!(advance(&mut app, 50), [false]);
    }

    #[test]
    fn drag_waits_for_release() {
        let mut app = app();
        button(&mut app, ButtonState::Pressed);
        assert!(advance(&mut app, 16).is_empty());
        assert!(advance(&mut app, 300).is_empty());
        button(&mut app, ButtonState::Released);
        assert!(advance(&mut app, 300).is_empty());
        assert_eq!(advance(&mut app, 250), [false]);
    }
}
