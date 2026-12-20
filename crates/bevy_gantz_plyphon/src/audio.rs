//! The output stream and the measurements it sends to the main thread.

use crate::UnitRegistrar;
use crate::alloc::MAX_BUFFERS;
#[cfg(target_arch = "wasm32")]
use bevy_ecs::prelude::{NonSend, Res};
use bevy_gantz::EvalEpoch;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use plyphon::{Controller, Nrt, Options, World, engine};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;
use web_time::Instant;

#[cfg(test)]
mod tests;

/// The in-process plyphon engine. The control handle, the NRT cleanup handle,
/// and the held cpal output stream, kept alive for audio to continue. The
/// plyphon [`World`] itself lives inside the stream's audio callback.
pub(super) struct DspEngine {
    pub(super) controller: Controller,
    pub(super) nrt: Nrt,
    pub(super) out_channels: usize,
    /// The first private audio-bus channel, after the hardware output and
    /// input banks, and how many follow. The range [`crate::alloc::BusAlloc`] hands out for
    /// `~bus` boundaries.
    pub(super) first_private_channel: usize,
    pub(super) private_channels: usize,
    /// The active output device's name, for the Settings > DSP status readout.
    pub(super) device: String,
    /// The output sample rate (Hz).
    pub(super) sample_rate: f64,
    /// What the audio callback measures.
    monitor: Monitor,
    /// The cpal output stream. Held to keep audio running. Paused on mute and
    /// played on unmute.
    stream: cpal::Stream,
    /// The audio callback's epoch anchor on the web, as `f64` bits. [`EvalEpoch`]
    /// seconds minus the stream's `AudioContext.currentTime` seconds at the same
    /// moment. The callback adds it to its context-time playback instant to feed
    /// [`World::fill_at`] an epoch time. Refreshed each frame by
    /// [`refresh_clock_offset`], which also absorbs context suspends.
    #[cfg(target_arch = "wasm32")]
    clock_offset: std::sync::Arc<AtomicU64>,
}

/// What the audio callback measures for the main thread, shared with it.
#[derive(Clone)]
struct Monitor {
    /// The share of each audio buffer's time that the engine spends filling
    /// it, smoothed, as `f32` bits. Measured on native only, since the web
    /// audio thread has no clock.
    load: std::sync::Arc<AtomicU32>,
    /// Each output channel's peak magnitude since the main thread last took
    /// it, as `f32` bits. See [`record_peaks`].
    peaks: std::sync::Arc<[AtomicU32]>,
}

/// The output meter's state between frames. See `provide_dsp_status_item`.
#[derive(Default)]
pub(super) struct MeterState {
    /// Each channel's shown level, from 0 to 1.
    levels: Vec<f32>,
    /// Until when each channel shows that it clipped.
    clipped_until: Vec<Option<Instant>>,
    /// When the levels last fell.
    last: Option<Instant>,
}

/// OSC and NTP fixed-point units per second. OSC time is 32.32 fixed point.
const OSC_UNITS_PER_SEC: f64 = 4_294_967_296.0;

/// The quietest level the output meter shows, in dB below full scale.
const METER_FLOOR_DB: f32 = -60.0;
/// How fast a meter level falls back, in full heights per second.
const METER_FALL: f32 = 1.5;
/// How long a meter channel shows that it clipped.
const CLIP_HOLD: Duration = Duration::from_secs(1);

impl DspEngine {
    pub(super) fn set_enabled(&self, enabled: bool) {
        let result = if enabled {
            self.stream.play()
        } else {
            self.stream.pause()
        };
        if let Err(e) = result {
            log::error!("bevy_gantz_plyphon: audio stream play/pause failed: {e}");
        }
    }

    pub(super) fn meter(&self, state: &mut MeterState) -> Vec<gantz_egui::widget::MeterLevel> {
        meter(state, &self.monitor.peaks, Instant::now())
    }

    pub(super) fn load(&self) -> f32 {
        f32::from_bits(self.monitor.load.load(Ordering::Relaxed))
    }
}

/// Convert monotonic [`EvalEpoch`] seconds to an absolute OSC/NTP engine-clock time.
pub(super) fn osc(secs: f64) -> u64 {
    (secs * OSC_UNITS_PER_SEC) as u64
}

/// Refresh the web audio callback's epoch anchor, [`DspEngine::clock_offset`].
/// [`EvalEpoch`] seconds minus the stream's `AudioContext.currentTime` seconds.
///
/// Both clocks advance in real time while the context runs, so the offset is
/// stable no matter when within a frame it is sampled. While the context is
/// suspended its `currentTime` freezes and the refreshed offset grows to
/// match, so the callback stays anchored across the autoplay gate before the
/// first user gesture, the mute toggle's pause, and any other stall.
#[cfg(target_arch = "wasm32")]
pub(super) fn refresh_clock_offset(dsp: Option<NonSend<DspEngine>>, epoch: Res<EvalEpoch>) {
    let Some(dsp) = dsp else {
        return;
    };
    let ctx_secs = dsp
        .stream
        .now()
        .duration_since(cpal::StreamInstant::ZERO)
        .as_secs_f64();
    let offset = epoch.now_secs() - ctx_secs;
    dsp.clock_offset
        .store(offset.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Whether this call is running on cpal's AudioWorklet audio thread.
///
/// cpal's AudioWorklet backend re-instantiates the wasm module on the audio
/// thread and re-runs `main` there. An application `main` must return early
/// when this is `true`, or the whole app would boot again on the audio thread.
/// Always `false` off the web or without the `audioworklet` feature.
pub fn on_worklet_thread() -> bool {
    #[cfg(all(target_arch = "wasm32", feature = "audioworklet"))]
    {
        web_sys::window().is_none()
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "audioworklet")))]
    {
        false
    }
}

/// The cpal host the output stream is built from. The platform default, or
/// cpal's AudioWorklet host on the web with the `audioworklet` feature. The
/// default there is the deprecated ScriptProcessor-based Web Audio host, which
/// runs audio on the main thread.
fn output_host() -> Option<cpal::Host> {
    #[cfg(all(target_arch = "wasm32", feature = "audioworklet"))]
    {
        cpal::host_from_id(cpal::HostId::AudioWorklet)
            .inspect_err(|err| {
                log::warn!(
                    "bevy_gantz_plyphon: {err}. AudioWorklet requires cross-origin isolation."
                );
            })
            .ok()
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "audioworklet")))]
    {
        Some(cpal::default_host())
    }
}

/// Build the plyphon engine and cpal output stream from the default output
/// device. Returns `None` if no device is available, and the app runs
/// silently. `epoch` is the shared monotonic clock the callback anchors the
/// engine clock to. `unit_registrars` register any custom units into the
/// controller's registry before the stream starts.
pub(super) fn build_dsp_engine(
    epoch: EvalEpoch,
    unit_registrars: &[UnitRegistrar],
) -> Option<DspEngine> {
    let host = output_host()?;
    let device = host.default_output_device()?;
    // cpal's `Device` `Display` is its name. cpal 0.18 has no `Device::name`,
    // so `Display` is used.
    let device_name = device.to_string();
    let supported = device.default_output_config().ok()?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate as f64;

    let options = Options {
        sample_rate,
        output_channels: channels,
        max_buffers: MAX_BUFFERS,
        ..Options::default()
    };
    // Private bus channels sit after the hardware output + input banks.
    let first_private_channel = options.output_channels + options.input_channels;
    let private_channels = options.audio_bus_channels;
    let (mut controller, nrt, world) = engine(options);

    // Register any custom units before the engine compiles a synth naming them.
    // The compiled GraphDef carries their fn-pointers to the audio thread.
    for register in unit_registrars {
        register(controller.registry_mut());
    }

    // Seed the web callback's epoch anchor. A fresh context's `currentTime` is
    // 0.0, so the offset starts as the epoch's elapsed seconds. The seed cannot
    // race the first callback because the worklet's async setup only runs once
    // this synchronous startup code returns to the JS event loop.
    let clock_offset = std::sync::Arc::new(AtomicU64::new(epoch.now_secs().to_bits()));
    let monitor = Monitor {
        load: std::sync::Arc::new(AtomicU32::new(0.0f32.to_bits())),
        peaks: (0..channels).map(|_| AtomicU32::new(0)).collect(),
    };
    let stream = build_stream(
        &device,
        config,
        channels,
        sample_format,
        world,
        epoch,
        clock_offset.clone(),
        monitor.clone(),
    )?;
    stream.play().ok()?;

    Some(DspEngine {
        controller,
        nrt,
        out_channels: channels,
        first_private_channel,
        private_channels,
        device: device_name,
        sample_rate,
        monitor,
        stream,
        #[cfg(target_arch = "wasm32")]
        clock_offset,
    })
}

/// Build the output stream, dispatching on the device's native sample format.
/// `world` is moved onto the audio thread and pulled once per callback.
fn build_stream(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    format: cpal::SampleFormat,
    world: World,
    epoch: EvalEpoch,
    clock_offset: std::sync::Arc<AtomicU64>,
    monitor: Monitor,
) -> Option<cpal::Stream> {
    match format {
        cpal::SampleFormat::F32 => build_typed::<f32>(
            device,
            config,
            channels,
            world,
            epoch,
            clock_offset,
            monitor,
        ),
        cpal::SampleFormat::I16 => build_typed::<i16>(
            device,
            config,
            channels,
            world,
            epoch,
            clock_offset,
            monitor,
        ),
        cpal::SampleFormat::U16 => build_typed::<u16>(
            device,
            config,
            channels,
            world,
            epoch,
            clock_offset,
            monitor,
        ),
        other => {
            log::error!("bevy_gantz_plyphon: unsupported sample format {other:?}");
            None
        }
    }
}

/// Construct a typed output stream, reblocking the engine's `f32` fill into the
/// device's sample format `T`.
fn build_typed<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    mut world: World,
    epoch: EvalEpoch,
    clock_offset: std::sync::Arc<AtomicU64>,
    monitor: Monitor,
) -> Option<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    // Reused interleaved `f32` scratch. The engine writes it, then it is
    // converted to `T`.
    let mut scratch: Vec<f32> = Vec::new();
    let sample_rate = f64::from(config.sample_rate);
    device
        .build_output_stream(
            config,
            move |output: &mut [T], info: &cpal::OutputCallbackInfo| {
                scratch.clear();
                scratch.resize(output.len(), 0.0);
                // Anchor the engine clock to the time this buffer is heard, on the
                // shared monotonic epoch. Scheduled control updates carry epoch
                // times, so they resolve to the right sample even as the audio
                // clock drifts against the epoch.
                #[cfg(not(target_arch = "wasm32"))]
                {
                    // The epoch is readable on the audio thread, so heard-time is
                    // now plus the callback-to-playback latency.
                    let _ = &clock_offset;
                    let ts = info.timestamp();
                    let ahead = ts.playback.duration_since(ts.callback).as_secs_f64();
                    let buffer_time = osc(epoch.now_secs() + ahead);
                    let start = Instant::now();
                    world.fill_at(&mut scratch, channels, buffer_time);
                    let frames = output.len() / channels.max(1);
                    record_load(&monitor.load, start.elapsed(), frames, sample_rate);
                }
                #[cfg(target_arch = "wasm32")]
                {
                    // No epoch clock here. An `AudioWorkletGlobalScope` has no
                    // `performance`. cpal stamps the callback with times on the
                    // `AudioContext.currentTime` timeline instead, so heard-time
                    // is the playback instant shifted onto the epoch by the
                    // main-thread-refreshed `clock_offset`.
                    let _ = (&epoch, sample_rate);
                    let playback_secs = info
                        .timestamp()
                        .playback
                        .duration_since(cpal::StreamInstant::ZERO)
                        .as_secs_f64();
                    let offset = f64::from_bits(clock_offset.load(Ordering::Relaxed));
                    world.fill_at(&mut scratch, channels, osc(playback_secs + offset));
                }
                record_peaks(&monitor.peaks, &scratch, channels);
                for (o, s) in output.iter_mut().zip(scratch.iter()) {
                    *o = T::from_sample(*s);
                }
            },
            |err| log::error!("bevy_gantz_plyphon: audio stream error: {err}"),
            None,
        )
        .ok()
}

/// Fold the time `busy` that filling `frames` frames at `sample_rate` took
/// into the smoothed `load`, the share of the buffer's time spent filling it.
#[cfg(not(target_arch = "wasm32"))]
fn record_load(load: &AtomicU32, busy: Duration, frames: usize, sample_rate: f64) {
    /// How much of each new measure the smoothed load takes.
    const SMOOTHING: f32 = 0.05;
    let budget = frames as f64 / sample_rate;
    if !(budget > 0.0) {
        return;
    }
    let now = (busy.as_secs_f64() / budget) as f32;
    let prev = f32::from_bits(load.load(Ordering::Relaxed));
    load.store(
        (prev + (now - prev) * SMOOTHING).to_bits(),
        Ordering::Relaxed,
    );
}

/// Raise each channel's peak in `peaks` to the largest magnitude among its
/// samples in the interleaved `samples` of `channels` channels.
fn record_peaks(peaks: &[AtomicU32], samples: &[f32], channels: usize) {
    for (channel, peak) in peaks.iter().enumerate().take(channels) {
        let max = samples
            .iter()
            .skip(channel)
            .step_by(channels)
            .map(|s| s.abs())
            .filter(|s| !s.is_nan())
            .fold(0.0f32, f32::max);
        // The bits of non-negative floats order as the floats do.
        peak.fetch_max(max.to_bits(), Ordering::Relaxed);
    }
}

/// The shown level of a `peak` magnitude, from 0 at [`METER_FLOOR_DB`] to 1
/// at full scale, so that quiet signals still show.
fn meter_level(peak: f32) -> f32 {
    let db = 20.0 * peak.log10();
    (1.0 - db / METER_FLOOR_DB).clamp(0.0, 1.0)
}

/// Take each channel's peak since the last frame into the meter's shown
/// levels. A level rises at once to a new peak and falls back at
/// [`METER_FALL`]. A channel that reached full scale shows that it clipped
/// for [`CLIP_HOLD`].
fn meter(
    state: &mut MeterState,
    peaks: &[AtomicU32],
    now: Instant,
) -> Vec<gantz_egui::widget::MeterLevel> {
    let n = peaks.len();
    state.levels.resize(n, 0.0);
    state.clipped_until.resize(n, None);
    let dt = state.last.map_or(0.0, |last| {
        now.saturating_duration_since(last).as_secs_f32()
    });
    state.last = Some(now);
    let channels = peaks.iter().zip(&mut state.levels);
    let channels = channels.zip(&mut state.clipped_until);
    channels
        .map(|((peak, level), clipped_until)| {
            let peak = f32::from_bits(peak.swap(0, Ordering::Relaxed));
            *level = meter_level(peak).max(*level - METER_FALL * dt);
            if peak >= 1.0 {
                *clipped_until = Some(now + CLIP_HOLD);
            }
            gantz_egui::widget::MeterLevel {
                level: *level,
                clipped: clipped_until.is_some_and(|until| now < until),
            }
        })
        .collect()
}
