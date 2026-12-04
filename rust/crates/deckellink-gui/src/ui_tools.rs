//! Page "Werkzeuge": tool table (list and form), tool file template and the CamCraft tab.

use egui::{RichText, ScrollArea, Ui, Vec2};

use deckellink_core::sim::py_g;
use deckellink_core::tooldb::{MAX_TOOL_NUMBER, PLACEHOLDERS};
use deckellink_core::toolmodel::ToolKind;

use crate::app::{Action, DeckelApp};
use crate::lib_app::LibAction;
use crate::theme::{message, screen_box, screen_key, Tone, DIM, ORANGE, TEXT, YELLOW};
use crate::tool_app::{ToolAction, ToolsView};

const PANEL_HEIGHT: f32 = 600.0;
const LIST_WIDTH: f32 = 420.0;

fn tool(app: &mut DeckelApp, action: ToolAction) {
    app.push(Action::Lib(LibAction::Tool(action)));
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    if let Some((ok, text)) = app.lib.tool_status.clone() {
        message(ui, if ok { Tone::Ok } else { Tone::Error }, &text, |_| {});
    }
    let mut action = None;
    ui.horizontal(|ui| {
        for (view, caption) in [
            (
                ToolsView::Tools,
                format!("Werkzeugtabelle ({}){}", app.lib.tools.len(), if app.tools_dirty() { " *" } else { "" }),
            ),
            (ToolsView::CamCraft, "CamCraft".to_string()),
        ] {
            let text = RichText::new(caption).monospace().size(15.0);
            if ui.selectable_label(app.lib.tools_view == view, text).clicked() {
                action = Some(ToolAction::View(view));
            }
        }
        if app.tools_dirty() {
            ui.label(RichText::new("* nicht gespeicherte Änderungen (F4 speichern)").color(ORANGE));
        }
    });
    if let Some(action) = action {
        tool(app, action);
    }
    ui.add_space(4.0);
    if app.lib.tools_view == ToolsView::Tools {
        crate::ui_extern::tools_sync_box(app, ui);
    }
    match app.lib.tools_view {
        ToolsView::Tools => {
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(LIST_WIDTH, PANEL_HEIGHT), column, |ui| {
                    ui.set_width(LIST_WIDTH);
                    tool_list(app, ui);
                });
                let rest = (ui.available_width() - 4.0).max(320.0);
                ui.allocate_ui_with_layout(Vec2::new(rest, PANEL_HEIGHT), column, |ui| {
                    ui.set_width(rest);
                    tool_form(app, ui);
                    tool_template(app, ui);
                });
            });
        }
        ToolsView::CamCraft => crate::ui_cam::page(app, ui),
    }
}

fn tool_list(app: &mut DeckelApp, ui: &mut Ui) {
    let mut clicked = None;
    screen_box(ui, "Werkzeugtabelle", |ui| {
        if app.lib.tools.is_empty() {
            ui.label(
                RichText::new("Noch keine Werkzeuge – F1 legt eines an oder im Reiter CamCraft einlesen.").color(DIM),
            );
        }
        ScrollArea::vertical().id_salt("tool-list").max_height(PANEL_HEIGHT - 60.0).auto_shrink([false, true]).show(
            ui,
            |ui| {
                for (index, t) in app.lib.tools.iter().enumerate() {
                    let selected = app.lib.tool_selected == Some(index);
                    let bad = !t.problems().is_empty();
                    let text = format!(
                        "T{:<6} Ø{:<7} L{:<8} {}",
                        t.number,
                        py_g(t.diameter),
                        if t.length > 0.0 { py_g(t.length) } else { "–".into() },
                        t.name
                    );
                    let color = if bad {
                        ORANGE
                    } else if selected {
                        YELLOW
                    } else {
                        TEXT
                    };
                    if ui.selectable_label(selected, RichText::new(text).monospace().color(color)).clicked() {
                        clicked = Some(index);
                    }
                }
            },
        );
    });
    if let Some(index) = clicked {
        tool(app, ToolAction::Select(index));
    }
}

fn drag(ui: &mut Ui, value: &mut f64, max: f64, suffix: &str) {
    ui.add(egui::DragValue::new(value).speed(0.1).range(0.0..=max).max_decimals(3).suffix(suffix));
}

fn tool_form(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(t) = app.lib.tool_selected.and_then(|i| app.lib.tools.get_mut(i)) else {
        screen_box(ui, "Werkzeug", |ui| {
            ui.label(RichText::new("Kein Werkzeug gewählt.").color(DIM));
        });
        return;
    };
    screen_box(ui, &format!("Werkzeug T{}", t.number), |ui| {
        egui::Grid::new("tool-form").num_columns(4).spacing([12.0, 5.0]).show(ui, |ui| {
            let label = |ui: &mut Ui, text: &str| {
                ui.label(RichText::new(text).monospace().color(DIM));
            };
            label(ui, "T-Nr.");
            ui.add(egui::DragValue::new(&mut t.number).range(1..=MAX_TOOL_NUMBER).speed(0.2));
            label(ui, "Werkzeugart");
            let current = ToolKind::from_text(&t.kind);
            egui::ComboBox::from_id_salt("tool-kind").width(230.0).selected_text(&t.kind).show_ui(ui, |ui| {
                for kind in ToolKind::ALL {
                    if ui.selectable_label(current == kind && t.kind == kind.label(), kind.label()).clicked() {
                        t.kind = kind.label().into();
                    }
                }
            });
            ui.end_row();
            label(ui, "Bezeichnung");
            ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(260.0));
            label(ui, "Schneiden");
            ui.add(egui::DragValue::new(&mut t.flutes).range(0..=99).speed(0.1));
            ui.end_row();
            label(ui, "Durchmesser Ø");
            drag(ui, &mut t.diameter, 1000.0, " mm");
            label(ui, "Länge L");
            drag(ui, &mut t.length, 2000.0, " mm");
            ui.end_row();
            label(ui, "Schneidenlänge");
            drag(ui, &mut t.cut_length, 1000.0, " mm");
            label(ui, "Auskragung");
            drag(ui, &mut t.stick_out, 1000.0, " mm");
            ui.end_row();
            label(ui, "M/I");
            ui.horizontal(|ui| {
                ui.radio_value(&mut t.inch, false, "M metrisch");
                ui.radio_value(&mut t.inch, true, "I Inch");
            });
            label(ui, "Drehzahl S");
            ui.add(
                egui::DragValue::new(&mut t.speed).speed(5.0).range(0.0..=100_000.0).max_decimals(0).suffix(" U/min"),
            );
            ui.end_row();
            label(ui, "F-Ebene FE");
            drag(ui, &mut t.feed, 100_000.0, " mm/min");
            label(ui, "F-Ebene/U FEU");
            drag(ui, &mut t.feed_rev, 100.0, " mm/U");
            ui.end_row();
            label(ui, "F-Zustellung FZ");
            drag(ui, &mut t.feed_depth, 100_000.0, " mm/min");
            label(ui, "F-Zustellung/U FZU");
            drag(ui, &mut t.feed_depth_rev, 100.0, " mm/U");
            ui.end_row();
            label(ui, "Versatz X / Y");
            ui.horizontal(|ui| {
                for axis in 0..2 {
                    if let Some(v) = t.offset.get_mut(axis) {
                        ui.add(
                            egui::DragValue::new(v).speed(0.1).range(-1000.0..=1000.0).max_decimals(3).suffix(" mm"),
                        );
                    }
                }
            });
            label(ui, "Versatz Z");
            if let Some(v) = t.offset.get_mut(2) {
                ui.add(egui::DragValue::new(v).speed(0.1).range(-1000.0..=1000.0).max_decimals(3).suffix(" mm"));
            }
            ui.end_row();
            label(ui, "Bemerkung");
            ui.add(egui::TextEdit::multiline(&mut t.note).desired_rows(2).desired_width(260.0));
            ui.end_row();
        });
        for problem in t.problems() {
            ui.label(RichText::new(format!("! {problem}")).color(ORANGE));
        }
        ui.label(
            RichText::new("Ø (Radius R = Ø/2), L und alle Werte ab M/I gehen in die Werkzeugtabelle %TT der Steuerung; Ø und L auch in den Grafik-Simulator.")
                .size(11.5)
                .color(DIM),
        );
    });
}

/// Tool file template (format of the control unknown, not verified).
fn tool_template(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Werkzeugdatei für die Steuerung (Vorlage, NICHT verifiziert)", |ui| {
        message(ui, Tone::Warn, "Format der DIALOG 11 nur teilweise bekannt", |ui| {
            ui.label(format!(
                "An der FP2A beobachtet (03.12.2026): %TT, dann je Werkzeug 'TT1 I/M:M R4 L160 S0 (3D Taster)', am Ende \
                 '?' und eine Prüfsumme (Summe aller Zeichen ohne Leerzeichen/Zeilenende, an 26 Dateien bestätigt) – \
                 beides ergänzt DeckelLink beim Erzeugen. Eine an der Steuerung ausgegebene Werkzeugdatei kann unverändert zurückgesendet werden. \
                 Die Vorlage wird zum Erzeugen und zum Einlesen (gemessene Längen) verwendet. Platzhalter: {}",
                PLACEHOLDERS.join(" ")
            ));
        });
        egui::Grid::new("tool-template").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            ui.label(RichText::new("Kopfzeilen:").monospace().color(DIM));
            ui.add(
                egui::TextEdit::multiline(&mut app.lib.template.header)
                    .desired_rows(2)
                    .font(egui::TextStyle::Monospace),
            );
            ui.end_row();
            ui.label(RichText::new("Zeile je Werkzeug:").monospace().color(DIM));
            ui.add(
                egui::TextEdit::singleline(&mut app.lib.template.line)
                    .desired_width(420.0)
                    .font(egui::TextStyle::Monospace),
            );
            ui.end_row();
            ui.label(RichText::new("Schlusszeilen:").monospace().color(DIM));
            ui.add(
                egui::TextEdit::multiline(&mut app.lib.template.footer)
                    .desired_rows(2)
                    .font(egui::TextStyle::Monospace),
            );
            ui.end_row();
        });
        ui.horizontal(|ui| {
            if ui
                .add(screen_key("Beobachtetes Format eintragen"))
                .on_hover_text("%TT / TT{T} I/M:M R{R} L{L} S0 ({NAME}) – an der FP2A beobachtet, nicht verifiziert")
                .clicked()
            {
                app.push(Action::Lib(LibAction::TemplateObserved));
            }
            if ui.add(screen_key("Vorlage speichern")).clicked() {
                app.push(Action::Lib(LibAction::TemplateSave));
            }
            let ready = app.lib.template.configured() && !app.lib.tools.is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Werkzeugdatei erzeugen → Senden"))
                .on_hover_text("Erzeugt die Datei aus der Vorlage und lädt sie auf der Seite „Senden PC → CNC“")
                .clicked()
            {
                app.push(Action::Lib(LibAction::ToolExport));
            }
        });
    });
}
