//! Top-level application state and egui update loop
//! this file has several jobs and handles most of them with dignity

use eframe::egui;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::audio::{loader::AudioBuffer, player::AudioPlayer, recorder::Recorder};
use crate::dsp::{
    formants::{FormantSettings, FormantTrack},
    job::DspJob,
    pitch::{PitchSettings, PitchTrack},
    spectrogram::{SpectrogramData, SpectrogramSettings},
};
use crate::annotation::textgrid::{EditHistory, TextGrid};

#[derive(Debug, Clone, PartialEq, Default)]
pub enum SaveFormat {
    #[default]
    Wav,
    Mp3,
}

/// Severity flavour for status-bar messages. Drives the colour the toolbar
/// renders the text in — you should be able to tell at a glance whether the
/// thing that just happened was good news
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct StatusMessage {
    pub text: String,
    pub kind: StatusKind,
}

impl StatusMessage {
    pub fn info(text: impl Into<String>) -> Self {
        Self { text: text.into(), kind: StatusKind::Info }
    }
    pub fn success(text: impl Into<String>) -> Self {
        Self { text: text.into(), kind: StatusKind::Success }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), kind: StatusKind::Error }
    }
}

/// Everything the recorder needs to remember between frames
pub struct RecordingState {
    pub recorder:     Recorder,
    pub started_at:   Option<Instant>,
    pub samples:      Vec<f32>,
    pub sample_rate:  u32,
    pub save_format:  SaveFormat,
}

impl RecordingState {
    pub fn new() -> Self {
        Self {
            recorder: Recorder::new(),
            started_at: None,
            samples: Vec::new(),
            sample_rate: 44100,
            save_format: SaveFormat::Wav,
        }
    }
}

impl Default for RecordingState {
    fn default() -> Self { Self::new() }
}

/// Computed DSP outputs, plus the GPU-side cache for the spectrogram
/// All `Option`s — None means "not computed yet (or just invalidated)"
#[derive(Default)]
pub struct DspResults {
    pub spectrogram:         Option<SpectrogramData>,
    pub pitch:               Option<PitchTrack>,
    pub formants:            Option<FormantTrack>,
    pub spectrogram_texture: Option<egui::TextureHandle>,
}

/// In-flight worker handles. Each becomes None once its result lands in DspResults
#[derive(Default)]
pub struct DspJobs {
    pub spectrogram: Option<DspJob<SpectrogramData>>,
    pub pitch:       Option<DspJob<PitchTrack>>,
    pub formants:    Option<DspJob<FormantTrack>>,
}

/// User-tweakable knobs that drive the DSP passes. Settings panel writes here
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DspParams {
    pub spectrogram: SpectrogramSettings,
    pub pitch:       PitchSettings,
    pub formants:    FormantSettings,
}

/// What's visible right now: time window, selection, and which overlays/panels
/// the user has on. Pretty much anything that affects "what the user sees" but
/// not "what's been computed" lives here
pub struct ViewState {
    pub start:            f64,
    pub end:              f64,
    pub selection:        Option<(f64, f64)>,
    selection_anchor:     Option<f64>,
    pub show_spectrogram: bool,
    pub show_pitch:       bool,
    pub show_formants:    bool,
    pub show_textgrid:    bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 5.0,
            selection: None,
            selection_anchor: None,
            show_spectrogram: true,
            show_pitch:       true,
            show_formants:    true,
            show_textgrid:    true,
        }
    }
}

/// Smallest visible window. Below this we'd start dividing by ~0 in time→pixel
/// math and the user would be lost in their own audio
const MIN_VIEW_DURATION: f64 = 1e-3;

impl ViewState {
    pub(crate) fn begin_selection(&mut self, anchor: f64) {
        self.selection_anchor = Some(anchor);
        self.selection = Some((anchor, anchor));
    }

    pub(crate) fn extend_selection(&mut self, end: f64) {
        if let Some(anchor) = self.selection_anchor {
            self.selection = Some((anchor.min(end), anchor.max(end)));
        }
    }

    pub(crate) fn finish_selection(&mut self) {
        self.selection_anchor = None;
    }

    /// Zoom in so the current selection fills the view. Clears the selection
    /// since you're now looking at exactly that range — no need to highlight
    pub fn zoom_to_selection(&mut self) {
        if let Some((s, e)) = self.selection {
            if e - s > MIN_VIEW_DURATION {
                self.start = s;
                self.end = e;
                self.selection = None;
            }
        }
    }

    /// Reset view to the whole loaded file
    pub fn zoom_to_full(&mut self, file_duration: Option<f64>) {
        self.start = 0.0;
        if let Some(d) = file_duration {
            self.end = d.max(MIN_VIEW_DURATION);
        }
    }

    /// Multiplicative zoom around a time anchor (kept at the same screen position).
    /// `factor` < 1 zooms in, > 1 zooms out. Clamps to [0, file_duration] when known
    pub fn zoom_around(&mut self, anchor: f64, factor: f64, file_duration: Option<f64>) {
        let cur_dur = self.end - self.start;
        if cur_dur <= 0.0 { return; }
        let new_dur = (cur_dur * factor).max(MIN_VIEW_DURATION);
        let rel = ((anchor - self.start) / cur_dur).clamp(0.0, 1.0);
        let mut new_start = anchor - rel * new_dur;
        let mut new_end = new_start + new_dur;

        // Clamp into [0, max_end]. If file_duration is unknown we let the right
        // side float — load_file will reset view.end anyway
        if let Some(max_end) = file_duration {
            let max_end = max_end.max(MIN_VIEW_DURATION);
            if new_dur >= max_end {
                new_start = 0.0;
                new_end = max_end;
            } else if new_start < 0.0 {
                new_start = 0.0;
                new_end = new_dur;
            } else if new_end > max_end {
                new_end = max_end;
                new_start = max_end - new_dur;
            }
        } else if new_start < 0.0 {
            new_start = 0.0;
            new_end = new_dur;
        }

        self.start = new_start;
        self.end = new_end;
    }
}

/// Floaty UI bits that aren't really part of the analysis state — modal toggles,
/// status bar. The kind of state that's allowed to be ephemeral
#[derive(Default)]
pub struct UiState {
    pub show_help:     bool,
    pub show_settings: bool,
    pub show_textgrid_editor: bool,
    pub confirm_discard_textgrid: bool,
    pub textgrid_timing: crate::ui::textgrid_editor::TimingControls,
    pub status:        Option<StatusMessage>,
}

impl UiState {
    pub fn info(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::info(text));
    }
    pub fn success(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::success(text));
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage::error(text));
    }
}

pub struct PraatlyApp {
    pub buffer:    Option<Arc<AudioBuffer>>,
    pub textgrid:  TextGrid,
    pub textgrid_path: Option<PathBuf>,
    pub textgrid_dirty: bool,
    pub textgrid_history: EditHistory,
    pub audio_path: Option<PathBuf>,
    pub player:    AudioPlayer,

    pub recording: RecordingState,
    pub dsp:       DspResults,
    pub jobs:      DspJobs,
    pub params:    DspParams,
    pub view:      ViewState,
    pub ui:        UiState,
}

impl PraatlyApp {
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.window_rounding = egui::Rounding::same(8.0);
        cc.egui_ctx.set_visuals(visuals);
        crate::annotation::textgrid::install_annotation_font(&cc.egui_ctx);

        let mut app = Self {
            buffer:    None,
            textgrid:  TextGrid::default(),
            textgrid_path: None,
            textgrid_dirty: false,
            textgrid_history: EditHistory::default(),
            audio_path: None,
            player:    AudioPlayer::new(),
            recording: RecordingState::new(),
            dsp:       DspResults::default(),
            jobs:      DspJobs::default(),
            params:    DspParams::default(),
            view:      ViewState::default(),
            ui:        UiState::default(),
        };

        if let Some(p) = path {
            app.load_file(p, &cc.egui_ctx);
        }
        app
    }

    pub fn load_file(&mut self, path: PathBuf, ctx: &egui::Context) {
        if self.textgrid_dirty {
            self.ui.error("Save a TextGrid copy or discard edits before opening other audio.");
            return;
        }
        match crate::audio::loader::load_audio(&path) {
            Ok(buf) => {
                self.close_textgrid();
                self.audio_path = Some(path.clone());
                self.view.zoom_to_full(Some(buf.duration_secs()));
                self.view.selection = None;
                let buf = Arc::new(buf);

                // Wipe any stale results — old data is for the wrong file now,
                // and any in-flight jobs from a previous load are quietly orphaned
                // (their senders will fail silently when they finally finish)
                self.dsp = DspResults::default();

                self.buffer = Some(buf);
                self.respawn_spectrogram(ctx);
                self.respawn_pitch(ctx);
                self.respawn_formants(ctx);
            }
            Err(e) => {
                log::error!("Failed to load {:?}: {}", path, e);
                self.ui.error(format!("Couldn't load file: {}", e));
            }
        }
    }

    pub fn open_textgrid(&mut self, path: PathBuf) {
        if self.buffer.is_none() || self.textgrid_dirty {
            self.ui.error("Open audio first, and save or discard any existing annotation edits.");
            return;
        }
        let parsed = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| TextGrid::from_bytes(&bytes).map_err(|e| e.to_string()));
        match parsed {
            Ok(grid) => {
                self.textgrid_history.reset(&grid);
                self.ui.textgrid_timing = Default::default();
                self.textgrid = grid;
                self.textgrid_path = Some(path);
                self.textgrid_dirty = false;
                self.view.show_textgrid = true;
                self.ui.show_textgrid_editor = true;
                self.ui.success("Opened TextGrid.");
            }
            Err(e) => self.ui.error(format!("Couldn't open {}: {e}", path.display())),
        }
    }

    pub fn save_textgrid_copy(&mut self, path: PathBuf) {
        if self.textgrid_path.is_none() {
            self.ui.error("No TextGrid is open.");
            return;
        }
        let result = self.textgrid.to_praat_long()
            .map_err(|e| e.to_string())
            .and_then(|content| write_new_textgrid(&path, content.as_bytes()).map_err(|e| e.to_string()));
        match result {
            Ok(()) => {
                self.textgrid_history.mark_saved(&self.textgrid);
                self.textgrid_path = Some(path);
                self.textgrid_dirty = false;
                self.ui.confirm_discard_textgrid = false;
                self.ui.success("Saved TextGrid copy.");
            }
            Err(e) => self.ui.error(format!("Couldn't save {}: {e}", path.display())),
        }
    }

    pub fn close_textgrid(&mut self) {
        self.textgrid_history = EditHistory::default();
        self.ui.textgrid_timing = Default::default();
        self.textgrid = TextGrid::default();
        self.textgrid_path = None;
        self.textgrid_dirty = false;
        self.ui.show_textgrid_editor = false;
        self.ui.confirm_discard_textgrid = false;
    }

    /// Re-run the spectrogram pass with the current settings, on a worker thread
    /// No-op if no audio is loaded
    pub fn respawn_spectrogram(&mut self, ctx: &egui::Context) {
        let Some(buf) = self.buffer.as_ref().map(Arc::clone) else { return; };
        let s = self.params.spectrogram;
        // Wipe the old result + texture immediately so the UI shows "loading"
        // instead of mismatched-stale
        self.dsp.spectrogram = None;
        self.dsp.spectrogram_texture = None;
        self.jobs.spectrogram = Some(DspJob::spawn(ctx.clone(), move || {
            crate::dsp::spectrogram::compute(&buf, s.window_size, s.overlap)
        }));
    }

    pub fn respawn_pitch(&mut self, ctx: &egui::Context) {
        let Some(buf) = self.buffer.as_ref().map(Arc::clone) else { return; };
        let s = self.params.pitch;
        self.dsp.pitch = None;
        self.jobs.pitch = Some(DspJob::spawn(ctx.clone(), move || {
            crate::dsp::pitch::extract(&buf, s)
        }));
    }

    pub fn respawn_formants(&mut self, ctx: &egui::Context) {
        let Some(buf) = self.buffer.as_ref().map(Arc::clone) else { return; };
        let s = self.params.formants;
        self.dsp.formants = None;
        self.jobs.formants = Some(DspJob::spawn(ctx.clone(), move || {
            crate::dsp::formants::extract(&buf, s)
        }));
    }

    /// Drain any DSP jobs that have completed and swap their results into place
    /// Cheap to call every frame — try_recv is non-blocking
    fn poll_dsp_jobs(&mut self) {
        if let Some(job) = &self.jobs.spectrogram {
            if let Some(result) = job.poll() {
                self.dsp.spectrogram = Some(result);
                self.jobs.spectrogram = None;
                // Force a texture rebuild on next paint — old pixels are
                // for a stale spectrogram (or there were no pixels to begin with)
                self.dsp.spectrogram_texture = None;
            }
        }
        if let Some(job) = &self.jobs.pitch {
            if let Some(result) = job.poll() {
                self.dsp.pitch = Some(result);
                self.jobs.pitch = None;
            }
        }
        if let Some(job) = &self.jobs.formants {
            if let Some(result) = job.poll() {
                self.dsp.formants = Some(result);
                self.jobs.formants = None;
            }
        }
    }

    /// Duration of the currently-loaded file in seconds, if any
    pub fn buffer_duration(&self) -> Option<f64> {
        self.buffer.as_deref().map(|b| b.duration_secs())
    }

    /// Save recorded samples to a WAV file at the given path
    pub fn save_recording_wav(&mut self, path: PathBuf) {
        if self.recording.samples.is_empty() {
            self.ui.info("Nothing recorded yet.");
            return;
        }
        match crate::audio::encoder::write_wav_mono_f32(
            &path,
            &self.recording.samples,
            self.recording.sample_rate,
        ) {
            Ok(()) => self.ui.success(format!(
                "Saved to {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )),
            Err(e) => self.ui.error(format!("WAV save failed: {}", e)),
        }
    }

    /// Save recorded samples to an MP3 file at the given path
    pub fn save_recording_mp3(&mut self, path: PathBuf) {
        if self.recording.samples.is_empty() {
            self.ui.info("Nothing recorded yet.");
            return;
        }
        match crate::audio::encoder::write_mp3_mono(
            &path,
            &self.recording.samples,
            self.recording.sample_rate,
        ) {
            Ok(()) => self.ui.success(format!(
                "Saved to {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )),
            Err(e) => self.ui.error(format!("MP3 save failed: {}", e)),
        }
    }
}

/// Save to a previously absent file, never truncate an existing annotation
/// (even if it was created after the dialog opened).
fn write_new_textgrid(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(path);
    }
    result
}

fn apply_zoom_shortcuts(ctx: &egui::Context, view: &mut ViewState, duration: Option<f64>) {
    if ctx.wants_keyboard_input() {
        return;
    }
    let (zoom_sel, zoom_all) = ctx.input(|i| if i.modifiers.alt || i.modifiers.ctrl || i.modifiers.mac_cmd {
        (false, false)
    } else { (
        i.key_pressed(egui::Key::Z) && !i.modifiers.shift,
        (i.key_pressed(egui::Key::Z) && i.modifiers.shift) || i.key_pressed(egui::Key::A),
    ) });
    if zoom_sel {
        view.zoom_to_selection();
    }
    if zoom_all {
        view.zoom_to_full(duration);
    }
}

impl eframe::App for PraatlyApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Pick up any DSP results that finished between frames. Cheap; try_recv is non-blocking
        self.poll_dsp_jobs();

        if self.textgrid_dirty && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ui.show_textgrid_editor = true;
            self.ui.error("Unsaved TextGrid edits. Save a copy or explicitly discard them, then close again.");
        }

        // Keyboard shortcuts
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            self.ui.show_help = !self.ui.show_help;
        }
        let duration = self.buffer_duration();
        apply_zoom_shortcuts(ctx, &mut self.view, duration);

        crate::ui::toolbar::show(ctx, self);

        // Help panel — renders as a floating window
        if self.ui.show_help {
            crate::ui::help::show(ctx, self);
        }
        if self.ui.show_settings {
            crate::ui::settings::show(ctx, self);
        }

        if self.ui.show_textgrid_editor {
            crate::ui::textgrid_editor::show(ctx, self);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let h = ui.available_height();
            crate::ui::waveform::show(ui, self, h * 0.25);
            if self.view.show_spectrogram {
                crate::ui::spectrogram::show(ui, self, h * 0.45);
            }
            if self.view.show_textgrid {
                crate::annotation::textgrid::show(ui, self, h * 0.30);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(start: f64, end: f64) -> ViewState {
        ViewState { start, end, ..ViewState::default() }
    }

    #[test]
    fn waveform_drag_replaces_old_range_and_keeps_the_press_anchor() {
        let mut v = view(0.0, 3.0);
        v.selection = Some((0.15, 0.45));
        v.begin_selection(1.85);
        v.extend_selection(2.25);
        assert_eq!(v.selection, Some((1.85, 2.25)));
        v.extend_selection(1.50);
        assert_eq!(v.selection, Some((1.50, 1.85)));
        v.extend_selection(2.10);
        assert_eq!(v.selection, Some((1.85, 2.10)));
        v.finish_selection();
        v.extend_selection(2.75);
        assert_eq!(v.selection, Some((1.85, 2.10)));
        v.begin_selection(2.25);
        v.extend_selection(1.85);
        assert_eq!(v.selection, Some((1.85, 2.25)));
    }

    #[test]
    fn editing_multiline_annotation_does_not_zoom() {
        let ctx = egui::Context::default();
        crate::annotation::textgrid::install_annotation_font(&ctx);
        let mut label = String::from("first\nsecond");
        let mut view = view(1.0, 6.0);
        view.selection = Some((2.0, 4.0));

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::ui::textgrid_editor::label_field(ui, &mut label).request_focus();
            });
        });
        assert_eq!(label, "first\nsecond");

        let mut input = egui::RawInput::default();
        input.events.extend([
            egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Text("z".to_owned()),
        ]);
        let _ = ctx.run(input, |ctx| {
            assert!(ctx.wants_keyboard_input());
            apply_zoom_shortcuts(ctx, &mut view, Some(10.0));
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(crate::ui::textgrid_editor::label_field(ui, &mut label).changed());
            });
        });
        assert_eq!(label.matches('\n').count(), 1);
        assert_eq!(label.replace('z', ""), "first\nsecond");
        assert_eq!((view.start, view.end, view.selection), (1.0, 6.0, Some((2.0, 4.0))));
    }

    #[test]
    fn annotation_save_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("annotation.TextGrid");
        write_new_textgrid(&path, b"original").unwrap();
        let error = write_new_textgrid(&path, b"replacement").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn zoom_to_selection_sets_bounds_and_clears_selection() {
        let mut v = view(0.0, 10.0);
        v.selection = Some((2.0, 5.0));
        v.zoom_to_selection();
        assert!((v.start - 2.0).abs() < 1e-9);
        assert!((v.end   - 5.0).abs() < 1e-9);
        assert!(v.selection.is_none());
    }

    #[test]
    fn zoom_to_selection_noop_without_selection() {
        let mut v = view(0.0, 10.0);
        v.zoom_to_selection();
        assert!((v.start - 0.0).abs() < 1e-9);
        assert!((v.end   - 10.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_to_selection_noop_for_zero_width_selection() {
        let mut v = view(0.0, 10.0);
        v.selection = Some((4.0, 4.0));
        v.zoom_to_selection();
        assert!((v.start - 0.0).abs() < 1e-9);
        assert!((v.end   - 10.0).abs() < 1e-9);
        // selection preserved since we didn't act
        assert_eq!(v.selection, Some((4.0, 4.0)));
    }

    #[test]
    fn zoom_to_full_resets_to_file_bounds() {
        let mut v = view(3.0, 7.0);
        v.zoom_to_full(Some(12.5));
        assert!((v.start - 0.0).abs() < 1e-9);
        assert!((v.end   - 12.5).abs() < 1e-9);
    }

    #[test]
    fn zoom_to_full_without_known_duration_only_resets_start() {
        let mut v = view(3.0, 7.0);
        v.zoom_to_full(None);
        assert_eq!(v.start, 0.0);
        // end untouched since we don't know how big the file is
        assert!((v.end - 7.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_around_in_keeps_anchor_at_same_relative_position() {
        // View [0, 10], anchor at t=2 (20% across). After zooming to 50%
        // duration, anchor should still be at the 20% mark
        let mut v = view(0.0, 10.0);
        v.zoom_around(2.0, 0.5, Some(100.0));
        let new_dur = v.end - v.start;
        assert!((new_dur - 5.0).abs() < 1e-9);
        let rel = (2.0 - v.start) / new_dur;
        assert!((rel - 0.2).abs() < 1e-6, "anchor drifted: rel = {}", rel);
    }

    #[test]
    fn zoom_around_clamps_to_left_edge() {
        // View [0.5, 1.5], anchor at the middle (t=1.0). Zoom out 4x →
        // new_dur=4, would put new_start at -1. Clamp to 0, shift right
        let mut v = view(0.5, 1.5);
        v.zoom_around(1.0, 4.0, Some(100.0));
        assert_eq!(v.start, 0.0);
        let new_dur = v.end - v.start;
        assert!((new_dur - 4.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_around_clamps_to_right_edge() {
        // View [8, 9], anchor at the middle (t=8.5). Zoom out 4x → new_end
        // would land at 10.5, past the 10s file end. Clamp to 10, shift left
        let mut v = view(8.0, 9.0);
        v.zoom_around(8.5, 4.0, Some(10.0));
        assert!((v.end   - 10.0).abs() < 1e-9);
        assert!((v.start - 6.0).abs()  < 1e-9);
        let new_dur = v.end - v.start;
        assert!((new_dur - 4.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_around_caps_at_file_duration() {
        // Zooming out beyond file duration should fill the whole file
        let mut v = view(2.0, 4.0);
        v.zoom_around(3.0, 100.0, Some(10.0));
        assert_eq!(v.start, 0.0);
        assert!((v.end - 10.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_around_respects_minimum_duration() {
        let mut v = view(0.0, 10.0);
        v.zoom_around(5.0, 0.0, Some(100.0));
        assert!(v.end - v.start >= MIN_VIEW_DURATION);
    }

}
