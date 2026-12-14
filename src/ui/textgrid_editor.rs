use std::path::Path;

use eframe::egui;

use crate::{
    annotation::textgrid::{TextGrid, Tier, TimingEdit},
    app::PraatlyApp,
};

#[derive(Default)]
pub struct TimingControls {
    tier: usize,
    index: usize,
    time: String,
    message: Option<String>,
    label_revision: u64,
}

impl TimingControls {
    fn show(&mut self, ui: &mut egui::Ui, grid: &TextGrid) -> Option<TimingEdit> {
        let tier_count = grid.tiers.len();
        if tier_count == 0 {
            return None;
        }
        self.tier = self.tier.min(tier_count - 1);
        ui.label("Timing: Tab / Shift+Tab to move, Enter or Space to activate a button.");
        ui.horizontal(|ui| {
            let previous = ui
                .add_enabled(self.tier > 0, egui::Button::new("Previous tier"))
                .clicked();
            let next = ui
                .add_enabled(self.tier + 1 < tier_count, egui::Button::new("Next tier"))
                .clicked();
            if previous || next {
                self.tier = if previous {
                    self.tier - 1
                } else {
                    self.tier + 1
                };
                self.index = 0;
                self.time.clear();
                self.message = None;
            }
            ui.label(format!(
                "{} of {}: {}",
                self.tier + 1,
                tier_count,
                grid.tiers[self.tier].name()
            ));
        });

        let (item, item_count) = match &grid.tiers[self.tier] {
            Tier::Interval { intervals, .. } => ("boundary", intervals.len().saturating_sub(1)),
            Tier::Point { points, .. } => ("point", points.len()),
        };
        self.index = self.index.min(item_count.saturating_sub(1));
        ui.horizontal(|ui| {
            let previous = ui
                .add_enabled(
                    self.index > 0,
                    egui::Button::new(format!("Previous {item}")),
                )
                .clicked();
            let next = ui
                .add_enabled(
                    self.index + 1 < item_count,
                    egui::Button::new(format!("Next {item}")),
                )
                .clicked();
            if previous || next {
                self.index = if previous {
                    self.index - 1
                } else {
                    self.index + 1
                };
                self.time.clear();
                self.message = None;
            }
            if let Some(selected) = self.selected_time(grid) {
                ui.label(format!(
                    "{} of {} at {} s",
                    self.index + 1,
                    item_count,
                    selected
                ));
            } else {
                ui.label(format!("No editable {item}"));
            }
        });

        let mut edit = None;
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.time)
                    .desired_width(100.0)
                    .hint_text("Seconds"),
            );
            response.on_hover_text("Enter the position in seconds from the start of the file.");
            if let Some(selected) = self.selected_time(grid) {
                if ui.button("Use selected time").clicked() {
                    self.time = selected.to_string();
                }
            }
        });
        ui.horizontal(|ui| {
            let insert = ui.button(format!("Insert {item}")).clicked();
            let move_item = ui
                .add_enabled(item_count > 0, egui::Button::new(format!("Move {item}")))
                .clicked();
            if insert || move_item {
                match self.time.trim().parse::<f64>() {
                    Ok(time) if time.is_finite() => {
                        edit = Some(if insert {
                            TimingEdit::Insert(time)
                        } else {
                            TimingEdit::Move {
                                index: self.index,
                                time,
                            }
                        });
                    }
                    _ => self.message = Some("Enter a finite time in seconds.".into()),
                }
            }
            if ui
                .add_enabled(item_count > 0, egui::Button::new(format!("Remove {item}")))
                .clicked()
            {
                edit = Some(TimingEdit::Remove(self.index));
            }
        });
        if let Some(message) = &self.message {
            ui.label(message);
        }
        edit
    }

    fn selected_time(&self, grid: &TextGrid) -> Option<f64> {
        match grid.tiers.get(self.tier)? {
            Tier::Interval { intervals, .. } if self.index + 1 < intervals.len() => {
                intervals.get(self.index).map(|interval| interval.end)
            }
            Tier::Point { points, .. } => points.get(self.index).map(|point| point.time),
            _ => None,
        }
    }
}

pub fn show(ctx: &egui::Context, app: &mut PraatlyApp) {
    let Some(path) = app.textgrid_path.as_ref() else {
        return;
    };
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let mut open = true;
    let mut label_edits = Vec::new();
    let mut timing_edit = None;
    let mut undo = false;
    let mut redo = false;
    let mut save_copy = false;
    let mut close_grid = false;
    let duration = app.buffer_duration();
    egui::Window::new("TextGrid annotations")
        .open(&mut open)
        .default_width(475.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(name);
                if app.textgrid_dirty {
                    ui.strong("Unsaved edits");
                }
            });
            ui.horizontal(|ui| {
                save_copy = ui.button("Save TextGrid copy…").on_hover_text(
                    "Choose a new file name. Existing files are never overwritten."
                ).clicked();
                if ui.button("Close TextGrid").clicked() {
                    if app.textgrid_dirty {
                        app.ui.confirm_discard_textgrid = true;
                    } else {
                        close_grid = true;
                    }
                }
            });
            if duration.is_some_and(|audio_end| app.textgrid.xmin < -0.01 || app.textgrid.xmax > audio_end + 0.01) {
                ui.label("The TextGrid extends beyond the audio timeline. Check that the files correspond.");
            }
            if app.ui.confirm_discard_textgrid {
                ui.horizontal(|ui| {
                    ui.strong("Discard unsaved TextGrid edits?");
                    if ui.button("Discard and close").clicked() {
                        close_grid = true;
                    }
                    if ui.button("Keep editing").clicked() {
                        app.ui.confirm_discard_textgrid = false;
                    }
                });
            }
            ui.add_enabled_ui(!app.ui.confirm_discard_textgrid, |ui| {
                ui.push_id(path, |ui| {
            ui.horizontal(|ui| {
                undo = ui.add_enabled(app.textgrid_history.can_undo(), egui::Button::new("Undo grid edit")).clicked();
                redo = ui.add_enabled(app.textgrid_history.can_redo(), egui::Button::new("Redo grid edit")).clicked();
            });
            if !app.ui.confirm_discard_textgrid {
                match history_shortcut(ctx) {
                    Some(HistoryShortcut::Undo) => undo = true,
                    Some(HistoryShortcut::Redo) => redo = true,
                    None => {}
                }
            }
            timing_edit = app.ui.textgrid_timing.show(ui, &app.textgrid);
            ui.separator();
            ui.label("Labels");
            egui::ScrollArea::vertical().max_height(395.0).show(ui, |ui| {
                if app.textgrid.tiers.is_empty() {
                    ui.label("This TextGrid contains no tiers.");
                }
                for (index, tier) in app.textgrid.tiers.iter().enumerate() {
                    let kind = match tier {
                        Tier::Interval { .. } => "Intervals",
                        Tier::Point { .. } => "Points",
                    };
                    let title = format!("{} ({kind})", tier.name());
                    ui.push_id(index, |ui| {
                        egui::CollapsingHeader::new(title).default_open(index == 0).show(ui, |ui| {
                            match tier {
                                Tier::Interval { intervals, .. } => {
                                    for (i, interval) in intervals.iter().enumerate() {
                                        ui.push_id((i, app.ui.textgrid_timing.label_revision), |ui| ui.horizontal(|ui| {
                                            ui.monospace(format!("{:.3}–{:.3} s", interval.start, interval.end));
                                            let mut text = interval.label.clone();
                                            if label_field(ui, &mut text).changed() {
                                                label_edits.push((index, i, text));
                                            }
                                        }));
                                    }
                                }
                                Tier::Point { points, .. } => {
                                    for (i, point) in points.iter().enumerate() {
                                        ui.push_id((i, app.ui.textgrid_timing.label_revision), |ui| ui.horizontal(|ui| {
                                            ui.monospace(format!("{:.3} s", point.time));
                                            let mut text = point.label.clone();
                                            if label_field(ui, &mut text).changed() {
                                                label_edits.push((index, i, text));
                                            }
                                        }));
                                    }
                                }
                            }
                        });
                    });
                }
            });
                });
            });
        });
    if !label_edits.is_empty() {
        let before = app.textgrid.clone();
        for (tier, index, text) in label_edits {
            match &mut app.textgrid.tiers[tier] {
                Tier::Interval { intervals, .. } => intervals[index].label = text,
                Tier::Point { points, .. } => points[index].label = text,
            }
        }
        app.textgrid_history.record(before, &app.textgrid);
    }
    if let Some(edit) = timing_edit {
        let controls = &mut app.ui.textgrid_timing;
        let before = app.textgrid.clone();
        match app.textgrid.edit_timing(controls.tier, edit) {
            Ok(selection) => {
                controls.index = selection.unwrap_or_else(|| controls.index.saturating_sub(1));
                controls.message = Some("Timing updated.".into());
                if before != app.textgrid {
                    controls.label_revision = controls.label_revision.wrapping_add(1);
                }
                app.textgrid_history.record(before, &app.textgrid);
            }
            Err(message) => controls.message = Some(message),
        }
    } else if undo || redo {
        if undo {
            app.textgrid_history.undo(&mut app.textgrid);
        } else {
            app.textgrid_history.redo(&mut app.textgrid);
        }
        app.ui.textgrid_timing.message = None;
        app.ui.textgrid_timing.label_revision =
            app.ui.textgrid_timing.label_revision.wrapping_add(1);
    }
    app.textgrid_dirty = app.textgrid_history.is_dirty(&app.textgrid);
    app.ui.show_textgrid_editor = open;
    if close_grid {
        app.close_textgrid();
        return;
    }
    if save_copy {
        let stem = path
            .file_stem()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        let mut dialog = rfd::FileDialog::new()
            .add_filter("Praat TextGrid", &["TextGrid", "textgrid"])
            .set_file_name(format!("{stem}-edited.TextGrid"));
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            dialog = dialog.set_directory(parent);
        }
        if let Some(path) = dialog.save_file() {
            let path = if path.extension().is_none() {
                path.with_extension("TextGrid")
            } else {
                path
            };
            app.save_textgrid_copy(path);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum HistoryShortcut {
    Undo,
    Redo,
}

fn history_shortcut(ctx: &egui::Context) -> Option<HistoryShortcut> {
    let focused = ctx.memory(|memory| memory.focused());
    if focused.is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some()) {
        return None;
    }
    ctx.input_mut(|input| {
        use egui::{Key, Modifiers};
        if input.modifiers.alt {
            None
        } else if input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
            Some(HistoryShortcut::Redo)
        } else if input.consume_key(Modifiers::COMMAND, Key::Z) {
            Some(HistoryShortcut::Undo)
        } else {
            None
        }
    })
}

pub fn open_dialog(app: &mut PraatlyApp) {
    let mut dialog = rfd::FileDialog::new().add_filter("Praat TextGrid", &["TextGrid", "textgrid"]);
    if let Some(parent) = app
        .audio_path
        .as_deref()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
    {
        dialog = dialog.set_directory(parent);
    }
    if let Some(path) = dialog.pick_file() {
        app.open_textgrid(path);
    }
}

pub(crate) fn label_field(ui: &mut egui::Ui, label: &mut String) -> egui::Response {
    ui.add(egui::TextEdit::multiline(label).desired_rows(1).font(
        egui::FontId::new(ui.text_style_height(&egui::TextStyle::Body),
            crate::annotation::textgrid::annotation_family()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn grid_shortcuts_distinguish_redo_and_respect_text_focus() {
        let ctx = egui::Context::default();
        crate::annotation::textgrid::install_annotation_font(&ctx);
        let command = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
        for (input, expected) in [
            (key(command), Some(HistoryShortcut::Undo)),
            (
                key(command | egui::Modifiers::SHIFT),
                Some(HistoryShortcut::Redo),
            ),
            (key(command | egui::Modifiers::ALT), None),
            (key(egui::Modifiers::NONE), None),
        ] {
            let _ = ctx.run(input, |ctx| assert_eq!(history_shortcut(ctx), expected));
        }

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.button("Undo grid edit").request_focus();
            });
        });
        let _ = ctx.run(key(command), |ctx| {
            assert!(ctx.wants_keyboard_input());
            assert_eq!(history_shortcut(ctx), Some(HistoryShortcut::Undo));
        });

        let mut label = "test label".into();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                label_field(ui, &mut label).request_focus();
            });
        });
        let _ = ctx.run(key(command), |ctx| {
            assert!(ctx.wants_keyboard_input());
            assert_eq!(history_shortcut(ctx), None);
        });
    }
}
