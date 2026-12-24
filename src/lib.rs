//! dvd.step: a step-sequenced read-error effect. Up to three lanes in series, each lane
//! is one device (skip, scratch, spin, crush, error) with variants per step, trig
//! conditions, parameter locks, an optional glitch-repeat style motion and a fill.

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

pub mod display;
pub mod dsp;
mod editor;
pub mod pattern;

pub use dsp::{Engine, Globals};
use pattern::{Pattern, Preset, MAX_LANES};

#[derive(Params)]
pub struct DvdParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "pattern3"]
    pub pattern: Arc<RwLock<Pattern>>,
    #[persist = "user-presets"]
    pub user_presets: Arc<RwLock<Vec<Preset>>>,
    #[persist = "preset-name"]
    pub preset_name: Arc<RwLock<String>>,
    #[persist = "look"]
    pub look: Arc<RwLock<u8>>,

    #[id = "bypass"]
    pub bypass: BoolParam,

    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "wear"]
    pub wear: FloatParam,
    #[id = "seed"]
    pub seed: IntParam,
    #[id = "gain"]
    pub gain: FloatParam,
}

impl Default for DvdParams {
    fn default() -> Self {
        DvdParams {
            editor_state: EguiState::from_size(editor::WIDTH, editor::height_for(1)),
            pattern: Arc::new(RwLock::new(Pattern::default())),
            user_presets: Arc::new(RwLock::new(Vec::new())),
            look: Arc::new(RwLock::new(0)),
            preset_name: Arc::new(RwLock::new(pattern::presets()[1].name.clone())),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
            mix: FloatParam::new("Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            wear: FloatParam::new("Wear", 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            seed: IntParam::new("Seed", 20, IntRange::Linear { min: 0, max: 999 }),
            gain: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-24.0),
                    max: util::db_to_gain(12.0),
                    factor: FloatRange::gain_skew_factor(-24.0, 12.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        }
    }
}

/// What the audio thread tells the window, ~once per block.
pub struct Vis {
    pub angle: AtomicF32,
    pub lead: AtomicU8,
    pub tempo: AtomicF32,
    pub level: AtomicF32,
    pub playing: AtomicBool,
    pub steps: [AtomicI32; MAX_LANES],
    pub cycles: [AtomicI32; MAX_LANES],
    pub active: [AtomicBool; MAX_LANES],
    pub var: [AtomicU8; MAX_LANES],
    pub fill: [AtomicBool; MAX_LANES],
    pub progress: AtomicF32,
    pub crush: AtomicF32,
    pub error: AtomicBool,
    pub motion: AtomicBool,
    /// The segment the lead read head loops (beats, 0 = none) and where it is in it.
    pub loop_beats: AtomicF32,
    pub loop_pos: AtomicF32,
    /// Jump counters per lane: the window flashes the disc when one goes up.
    pub jumps: [AtomicU32; MAX_LANES],
    pub m_rate: [AtomicU8; MAX_LANES],
}

impl Default for Vis {
    fn default() -> Self {
        Vis {
            angle: AtomicF32::new(0.0),
            lead: AtomicU8::new(0),
            tempo: AtomicF32::new(120.0),
            level: AtomicF32::new(0.0),
            playing: AtomicBool::new(false),
            steps: Default::default(),
            cycles: Default::default(),
            active: Default::default(),
            var: Default::default(),
            fill: Default::default(),
            progress: AtomicF32::new(0.0),
            crush: AtomicF32::new(0.0),
            error: AtomicBool::new(false),
            motion: AtomicBool::new(false),
            loop_beats: AtomicF32::new(0.0),
            loop_pos: AtomicF32::new(0.0),
            jumps: Default::default(),
            m_rate: Default::default(),
        }
    }
}

pub struct DvdStep {
    params: Arc<DvdParams>,
    vis: Arc<Vis>,
    engine: Engine,
    local: Pattern,
    sr: f32,
    free_beat: f64,
    was_playing: bool,
    run_gain: f32,
}

impl Default for DvdStep {
    fn default() -> Self {
        let mut local = Pattern::default();
        local.sanitize();
        DvdStep {
            params: Arc::new(DvdParams::default()),
            vis: Arc::new(Vis::default()),
            engine: Engine::new(),
            local,
            sr: 48000.0,
            free_beat: 0.0,
            was_playing: false,
            run_gain: 0.0,
        }
    }
}

impl Plugin for DvdStep {
    const NAME: &'static str = "dvd.step";
    const VENDOR: &'static str = "DVD";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.vis.clone())
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sr = config.sample_rate;
        if let Ok(mut p) = self.params.pattern.write() {
            p.sanitize();
            self.local = p.clone();
        }
        true
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        if let Ok(p) = self.params.pattern.try_read() {
            self.local.clone_from(&p);
        }

        let transport = context.transport();
        let tempo = transport.tempo.unwrap_or(120.0).max(20.0);
        // the sequencer only runs with the host transport and always sits on the host's grid
        let playing = transport.playing;
        let mut beat = transport.pos_beats().unwrap_or(self.free_beat);
        if playing && !self.was_playing {
            // fresh start: no trigger left over from before the stop
            self.engine.reset();
            self.run_gain = 0.0;
        }
        self.was_playing = playing;
        let inc = if playing {
            tempo / 60.0 / f64::from(self.sr)
        } else {
            0.0
        };
        // 10 ms fade between the sequencer and plain dry on stop/start
        let run_step = 1.0 / (0.010 * self.sr);

        let g = Globals {
            sr: self.sr,
            tempo,
            seed: self.params.seed.value() as u64,
            wear: self.params.wear.value(),
        };
        let mix = if self.params.bypass.value() {
            0.0
        } else {
            self.params.mix.value()
        };

        let mut peak = 0.0f32;
        for mut frame in buffer.iter_samples() {
            let gain = self.params.gain.smoothed.next();
            let mut it = frame.iter_mut();
            let (Some(l), Some(r)) = (it.next(), it.next()) else {
                continue;
            };
            let dry = [*l, *r];
            let target = if playing { 1.0 } else { 0.0 };
            if self.run_gain < target {
                self.run_gain = (self.run_gain + run_step).min(1.0);
            } else if self.run_gain > target {
                self.run_gain = (self.run_gain - run_step).max(0.0);
            }
            let wet = if playing || self.run_gain > 0.0 {
                // on stop the running trigger plays on (beat frozen, no new steps) while it fades
                let w = self.engine.process(dry, beat, &self.local, &g);
                if !playing && self.run_gain <= 0.0 {
                    self.engine.reset();
                }
                [
                    dry[0] + (w[0] - dry[0]) * self.run_gain,
                    dry[1] + (w[1] - dry[1]) * self.run_gain,
                ]
            } else {
                self.engine.idle(dry);
                dry
            };
            let o0 = (dry[0] + (wet[0] - dry[0]) * mix) * gain;
            let o1 = (dry[1] + (wet[1] - dry[1]) * mix) * gain;
            *l = if o0.is_finite() { o0 } else { 0.0 };
            *r = if o1.is_finite() { o1 } else { 0.0 };
            peak = peak.max(l.abs()).max(r.abs());
            beat += inc;
        }
        self.free_beat = beat;

        // publish for the window: the disc follows the lead lane's read head
        let lead = self.engine.lead(&self.local);
        let lv = self.engine.stages[lead].vis;
        let v = &self.vis;
        let angle = (beat - f64::from(lv.lag_beats)) * 0.5;
        v.angle
            .store(angle.rem_euclid(1.0) as f32, Ordering::Relaxed);
        v.lead.store(lead as u8, Ordering::Relaxed);
        v.tempo.store(tempo as f32, Ordering::Relaxed);
        v.level.store(peak, Ordering::Relaxed);
        v.playing.store(playing, Ordering::Relaxed);
        v.progress.store(lv.progress, Ordering::Relaxed);
        v.crush.store(lv.crush, Ordering::Relaxed);
        v.error.store(lv.error, Ordering::Relaxed);
        v.motion.store(lv.motion, Ordering::Relaxed);
        v.loop_beats.store(lv.loop_beats, Ordering::Relaxed);
        v.loop_pos.store(lv.loop_pos, Ordering::Relaxed);
        for (i, s) in self.engine.stages.iter().enumerate() {
            v.steps[i].store(s.vis.step, Ordering::Relaxed);
            v.cycles[i].store(s.vis.cycle, Ordering::Relaxed);
            v.active[i].store(s.vis.active, Ordering::Relaxed);
            v.var[i].store(s.vis.var, Ordering::Relaxed);
            v.fill[i].store(s.vis.fill, Ordering::Relaxed);
            v.jumps[i].store(s.vis.jumps, Ordering::Relaxed);
            v.m_rate[i].store(s.vis.m_rate, Ordering::Relaxed);
        }

        ProcessStatus::Normal
    }
}

impl ClapPlugin for DvdStep {
    const CLAP_ID: &'static str = "audio.dvd.dvd-step";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Read-error devices on a step sequencer, with a spinning disc");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Glitch,
        ClapFeature::Distortion,
    ];
}

impl Vst3Plugin for DvdStep {
    const VST3_CLASS_ID: [u8; 16] = *b"dvdstep.readerr1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Fx,
        Vst3SubCategory::Distortion,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(DvdStep);
nih_export_vst3!(DvdStep);
