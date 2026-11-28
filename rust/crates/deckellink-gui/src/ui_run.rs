//! Run time box and live view of the drip feed on the transfer page.

use egui::{Color32, RichText, ScrollArea, Ui, Vec2};

use deckellink_core::runtime::RunMode;

use crate::app::DeckelApp;
use crate::logic::format_duration;
use crate::theme::{fields, message, screen_box, Tone, DIM, GREEN, TEXT, YELLOW};

fn clock_after(seconds: f64) -> String {
    let Ok(delta) = chrono::Duration::from_std(std::time::Duration::from_secs_f64(seconds.clamp(0.0, 86_400.0 * 7.0)))
    else {
        return "-".into();
    };
    (chrono::Local::now() + delta).format("%H:%M").to_string()
}

/// Run time: elapsed, estimate, remaining, measured result and learned factor.
pub fn run_box(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(run) = app.run.clone() else { return };
    let now = app.monotonic();
    let elapsed = run.elapsed(now);
    let title = format!("Laufzeit – {} {}", run.mode.label(), run.program);
    screen_box(ui, &title, |ui| {
        let mut rows: Vec<(&str, String)> = Vec::new();
        match &run.finished {
            None => {
                rows.push((
                    "Läuft seit",
                    if run.started.is_some() { format_duration(elapsed) } else { "wartet auf die CNC …".into() },
                ));
                rows.push((
                    "Voraussichtlich gesamt",
                    run.predicted_total().map_or_else(|| "wird berechnet …".into(), format_duration),
                ));
                if let Some(remaining) = app.run_remaining().filter(|_| run.started.is_some()) {
                    rows.push((
                        "Voraussichtlich noch",
                        format!("{}  (Ende etwa {} Uhr)", format_duration(remaining), clock_after(remaining)),
                    ));
                }
            }
            Some(finish) => {
                rows.push(("Tatsächliche Laufzeit", format_duration(finish.actual_s)));
                if let Some(predicted) = finish.predicted_s {
                    rows.push(("Vorher geschätzt", format_duration(predicted)));
                    if predicted > 0.0 {
                        let deviation = (finish.actual_s - predicted) / predicted * 100.0;
                        rows.push(("Abweichung", format!("{deviation:+.0} %")));
                    }
                }
                rows.push((
                    "Ergebnis",
                    if finish.completed {
                        "vollständig".into()
                    } else {
                        "abgebrochen (zählt nicht zum Lernen)".into()
                    },
                ));
                rows.push(("Nächste Schätzung", finish.next_correction.describe()));
            }
        }
        rows.push(("Schätzgrundlage", run.estimate_basis().into()));
        rows.push(("Korrektur aus Erfahrung", run.correction.describe()));
        if let Some(previous) = &run.previous {
            rows.push((
                "Letzter Lauf dieses Programms",
                format!(
                    "{}  ({})",
                    format_duration(previous.actual_s),
                    previous.timestamp.replace('T', " ").get(..16).unwrap_or("")
                ),
            ));
        }
        if run.simulated {
            rows.push(("Hinweis", "Simulation: diese Zeiten lernen nur für den Simulationsmodus".into()));
        }
        fields(ui, "run-fields", &rows);
        let mut notify = app.notify_run_end_enabled();
        if ui.checkbox(&mut notify, "Meldung am Ende (Fenster blinkt in der Taskleiste)").changed() {
            app.set_notify_run_end(notify);
        }
        if run.mode == RunMode::DripFeed {
            ui.label(
                RichText::new(
                    "Die Laufzeit beginnt, wenn die CNC den ersten Satz anfordert, und endet mit dem letzten gelieferten \
                     Satz. Sätze im Puffer der CNC laufen danach noch kurz weiter – das gleicht der gelernte Faktor aus.",
                )
                .size(11.5)
                .color(DIM),
            );
        }
    });
}

/// Live view of the drip feed: the whole program with the part currently requested by the CNC.
pub fn live_view(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(run) = app.run.clone() else { return };
    if run.mode != RunMode::DripFeed || app.sim.follow_path.as_ref() != Some(&run.path) {
        return;
    }
    let line = app.sim.follow_line.unwrap_or(0);
    let title = if line > 0 { format!("Live-Ansicht – übertragen bis Zeile {line}") } else { "Live-Ansicht".into() };
    screen_box(ui, &title, |ui| {
        message(ui, Tone::Info, "Übertragungsstand, nicht die Maschinenposition", |ui| {
            ui.label(
                "Markiert ist der zuletzt von der CNC angeforderte Satz. Die CNC puffert einige Sätze; der gerade \
                 bearbeitete Satz liegt etwas davor. Grün: bereits geliefert.",
            );
        });
        let height = 380.0;
        let width = ui.available_width();
        let list_width = (width * 0.38).max(260.0);
        ui.horizontal_top(|ui| {
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(Vec2::new(list_width, height), column, |ui| {
                ui.set_min_size(Vec2::new(list_width, height));
                ScrollArea::both().id_salt("live-listing").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (index, text) in app.sim.text.lines().enumerate() {
                        let number = index + 1;
                        let row = format!("{number:>5}  {text}");
                        let rich = if number == line {
                            RichText::new(row).monospace().color(Color32::BLACK).background_color(YELLOW)
                        } else if number < line {
                            RichText::new(row).monospace().color(GREEN)
                        } else {
                            RichText::new(row).monospace().color(TEXT)
                        };
                        let response = ui.add(egui::Label::new(rich).extend());
                        if number == line {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                });
            });
            let graphic_width = (ui.available_width() - 8.0).max(200.0);
            ui.allocate_ui_with_layout(Vec2::new(graphic_width, height), column, |ui| {
                if app.sim.playback.is_some() {
                    crate::ui_sim::graphic(app, ui, Vec2::new(graphic_width, height));
                } else {
                    ui.label(RichText::new("Grafik wird berechnet …").monospace().color(DIM));
                }
            });
        });
    });
}
