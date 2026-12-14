use eframe::egui;
use crate::app::PraatlyApp;

pub fn show(ui: &mut egui::Ui, app: &mut PraatlyApp, height: f32) {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(16, 16, 22));

    let Some(buf) = &app.buffer else {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER,
            "Open a file to begin", egui::FontId::default(), egui::Color32::GRAY);
        return;
    };

    let mono = buf.slice_mono(app.view.start, app.view.end);
    if mono.is_empty() { return; }

    // one pixel column = one chunk of samples, drawn as a min/max vertical line
    // lossy? yes. fast? also yes. this is a workbench not an oscilloscope. woot
    let width = rect.width() as usize;
    let chunk  = (mono.len() / width).max(1);
    let mid_y  = rect.center().y;
    let scale  = rect.height() * 0.44; // 0.44 — leaves breathing room at top and bottom. lol
    let color  = egui::Color32::from_rgb(72, 152, 210);

    for (i, ch) in mono.chunks(chunk).enumerate() {
        let x   = rect.left() + i as f32 * rect.width() / (mono.len() / chunk) as f32;
        let min = ch.iter().cloned().fold(f32::INFINITY,     f32::min);
        let max = ch.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        painter.line_segment(
            [egui::pos2(x, mid_y - max * scale), egui::pos2(x, mid_y - min * scale)],
            egui::Stroke::new(1.0_f32, color),
        );
    }

    // Selection overlay
    if let Some((s, e)) = app.view.selection {
        let dur = app.view.end - app.view.start;
        let x0  = rect.left() + ((s - app.view.start) / dur) as f32 * rect.width();
        let x1  = rect.left() + ((e - app.view.start) / dur) as f32 * rect.width();
        painter.rect_filled(
            egui::Rect::from_x_y_ranges(x0..=x1, rect.y_range()),
            0.0, egui::Color32::from_rgba_unmultiplied(72, 152, 210, 45),
        );
    }

    if app.player.is_playing() {
        crate::ui::paint_playhead(&painter, rect, app.view.start, app.view.end,
            app.player.position_secs());
    }

    // Keep the original press time, not the left edge of the sorted range.
    // egui can recognize a drag after the pointer has already moved.
    let start = app.view.start;
    let end = app.view.end;
    let time_at = |pos: egui::Pos2| {
        let fraction = f64::from((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        start + fraction * (end - start)
    };
    let primary = egui::PointerButton::Primary;
    let pointer = response.interact_pointer_pos();
    if response.drag_started_by(primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()).or(pointer) {
            app.view.begin_selection(time_at(origin));
        }
    }
    if response.dragged_by(primary) || response.drag_stopped_by(primary) {
        if let Some(pos) = pointer {
            app.view.extend_selection(time_at(pos));
        }
    }
    if !response.dragged_by(primary) {
        app.view.finish_selection();
    }
    if response.double_clicked_by(primary) {
        app.view.selection = None;
    }

    // Mouse wheel / trackpad scroll = zoom around the cursor's time position.
    // Pinch-to-zoom on mac also feeds zoom_delta — multiply 'em together
    if response.hovered() {
        let (scroll_y, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        // scroll up → factor < 1 (zoom in); scroll down → factor > 1 (zoom out)
        // 0.0015 is the "feels okay on a trackpad" constant, derived by sliding it
        // around until it stopped annoying me
        let scroll_factor = (-scroll_y as f64 * 0.0015).exp();
        let factor = scroll_factor / pinch as f64;
        if (factor - 1.0).abs() > 1e-4 {
            if let Some(pos) = response.hover_pos() {
                let dur = app.view.end - app.view.start;
                let anchor = app.view.start + ((pos.x - rect.left()) as f64
                    / rect.width() as f64) * dur;
                app.view.zoom_around(anchor, factor, app.buffer_duration());
            }
        }
    }
}
