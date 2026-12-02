//! Tab "CamCraft" of the tools page: import, tool file for the control, measured lengths
//! back from the control and write-back into a new CamCraft file.

use std::path::Path;

use egui::{RichText, ScrollArea, Ui};

use deckellink_core::camcraft::LengthTarget;
use deckellink_core::library::EntryKind;
use deckellink_core::sim::py_g;
use deckellink_core::toolmodel::ToolKind;

use crate::app::{Action, DeckelApp};
use crate::lib_app::LibAction;
use crate::theme::{message, screen_box, screen_key, Tone, CYAN, DIM, GREEN, ORANGE, RED, TEXT, YELLOW};
use crate::tool_app::ToolAction;
use crate::tool_cam::{CamAction, RowState};

fn cam(app: &mut DeckelApp, action: CamAction) {
    app.push(Action::Lib(LibAction::Tool(ToolAction::Cam(action))));
}

fn head(ui: &mut Ui, titles: &[&str]) {
    for title in titles {
        ui.label(RichText::new(*title).monospace().color(YELLOW));
    }
    ui.end_row();
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    if let Some((ok, text)) = app.lib.cam.status.clone() {
        message(ui, if ok { Tone::Ok } else { Tone::Error }, &text, |_| {});
    }
    import_box(app, ui);
    export_box(app, ui);
    measured_box(app, ui);
    write_box(app, ui);
}

fn import_box(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "1 · Werkzeuge aus CamCraft einlesen", |ui| {
        ui.label(
            RichText::new(
                "CamCraft-Export (*.camtools) wählen. Nummer = Zahl vor dem „|“ im Namen, dazu Art, Ø, Schneidenlänge, \
                 Auskragung, Schaft, Schneiden, F/S, Schneidstoff, Bemerkungen und – wenn erkennbar – der SK40-Halter. \
                 Gemessene Längen L und Standzeitdaten bleiben erhalten. Die Datei selbst wird nicht verändert.",
            )
            .color(DIM),
        );
        if ui.add(screen_key("CamCraft-Export wählen …")).clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter("CamCraft", &["camtools", "json"]).pick_file() {
                cam(app, CamAction::Open(path));
            }
        }
        let Some(preview) = app.lib.cam.preview.clone() else { return };
        ui.label(RichText::new(format!("Vorschau: {}", preview.source.display())).monospace().color(CYAN));
        ScrollArea::vertical().id_salt("cam-import").max_height(320.0).show(ui, |ui| {
            egui::Grid::new("cam-import-grid").num_columns(8).striped(true).spacing([12.0, 3.0]).show(ui, |ui| {
                head(ui, &["T", "Bezeichnung", "Art", "Ø", "Schneide", "Auskragung", "Halter", "Status"]);
                for row in &preview.rows {
                    let Some(imported) = &row.imported else {
                        ui.label("?");
                        ui.label(RichText::new(&row.name).monospace().color(TEXT));
                        for _ in 0..5 {
                            ui.label("");
                        }
                        if let RowState::Invalid(err) = &row.state {
                            ui.label(RichText::new(err).monospace().color(RED));
                        }
                        ui.end_row();
                        continue;
                    };
                    let tool = &imported.tool;
                    ui.label(RichText::new(tool.number.to_string()).monospace().color(TEXT));
                    let name = ui.label(RichText::new(&tool.name).monospace().color(TEXT));
                    if !imported.notes.is_empty() {
                        name.on_hover_text(imported.notes.join("\n"));
                    }
                    ui.label(RichText::new(ToolKind::from_text(&tool.kind).label()).monospace().color(DIM));
                    ui.label(RichText::new(py_g(tool.diameter)).monospace().color(TEXT));
                    ui.label(RichText::new(py_g(tool.cut_length)).monospace().color(TEXT));
                    ui.label(RichText::new(py_g(tool.stick_out)).monospace().color(TEXT));
                    ui.label(
                        RichText::new(if tool.holder_id.is_empty() { "–" } else { tool.holder_id.as_str() })
                            .monospace()
                            .color(if tool.holder_id.is_empty() { ORANGE } else { DIM }),
                    );
                    let (text, color) = match &row.state {
                        RowState::New => ("neu".to_string(), GREEN),
                        RowState::Same => ("unverändert".to_string(), DIM),
                        RowState::Changed(list) => (format!("ändert: {}", list.join(", ")), YELLOW),
                        RowState::Invalid(err) => (err.clone(), RED),
                    };
                    ui.label(RichText::new(text).monospace().color(color));
                    ui.end_row();
                }
            });
        });
        ui.horizontal(|ui| {
            if ui.add(screen_key("In Werkzeugtabelle übernehmen")).clicked() {
                cam(app, CamAction::Apply);
            }
            if ui.add(screen_key("Verwerfen")).clicked() {
                cam(app, CamAction::Discard);
            }
        });
    });
}

fn export_box(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "2 · Werkzeugtabelle an die DIALOG 11", |ui| {
        message(ui, Tone::Warn, "Format der Werkzeugdatei NICHT verifiziert", |ui| {
            ui.label(
                "Das Werkzeugdatei-Format der DIALOG 11 ist nicht bekannt. Einmal eine Werkzeugdatei an der Steuerung \
                 ausgeben, auf der Seite Empfangen aufnehmen und danach im Reiter Werkzeuge die Vorlage (eine Zeile je \
                 Werkzeug, Platzhalter {T} {L} {R} …) genau nach diesem Muster einrichten. Dieselbe Vorlage wird auch \
                 zum Einlesen der gemessenen Längen (Schritt 3) verwendet.",
            );
        });
        let configured = app.lib.template.configured();
        ui.label(
            RichText::new(if configured {
                format!("Vorlagenzeile: {}", app.lib.template.line)
            } else {
                "Noch keine Vorlage eingerichtet.".into()
            })
            .monospace()
            .color(if configured { TEXT } else { ORANGE }),
        );
        if ui
            .add_enabled(configured, egui::Button::new("Werkzeugdatei erzeugen (Programmverwaltung)"))
            .on_hover_text(
                "Legt eine Werkzeugdatei in der Programmverwaltung an; gesendet wird über Übertragen mit Bestätigung",
            )
            .clicked()
        {
            app.push(Action::Lib(LibAction::ToolExport));
        }
    });
}

fn measured_box(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "3 · Gemessene Längen von der DIALOG 11 einlesen", |ui| {
        ui.label(
            RichText::new(
                "Längen an der Steuerung messen, die Werkzeugdatei ausgeben und auf der Seite Empfangen aufnehmen. \
                 Hier die empfangene Datei wählen: die Längen L (optional R) werden mit der Werkzeugtabelle verglichen \
                 und nach Bestätigung übernommen.",
            )
            .color(DIM),
        );
        let tool_files: Vec<(String, std::path::PathBuf)> = app
            .lib
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::Tools)
            .map(|e| (e.name.clone(), e.path.clone()))
            .collect();
        ui.horizontal_wrapped(|ui| {
            if ui.add(screen_key("Datei wählen …")).clicked() {
                if let Some(path) = rfd::FileDialog::new().set_directory(&app.paths.received).pick_file() {
                    cam(app, CamAction::OpenMeasured(path));
                }
            }
            for (name, path) in &tool_files {
                if ui.button(format!("aus Programmverwaltung: {name}")).clicked() {
                    cam(app, CamAction::OpenMeasured(path.clone()));
                }
            }
        });
        let Some((name, rows)) = app.lib.cam.measured.clone() else { return };
        ui.label(RichText::new(format!("Vergleich mit '{name}'")).monospace().color(CYAN));
        ScrollArea::vertical().id_salt("cam-measured").max_height(260.0).show(ui, |ui| {
            egui::Grid::new("cam-measured-grid").num_columns(4).striped(true).spacing([16.0, 3.0]).show(ui, |ui| {
                head(ui, &["T", "Länge L bisher → gemessen", "Radius R bisher → Datei", "Hinweis"]);
                for row in &rows {
                    let m = &row.measured;
                    ui.label(RichText::new(m.number.to_string()).monospace().color(TEXT));
                    let length = m.length.map_or("–".to_string(), py_g);
                    let changed = m.length.is_some_and(|l| (l - row.old_length).abs() > 0.0005);
                    ui.label(
                        RichText::new(format!("{} → {length}", py_g(row.old_length))).monospace().color(if changed {
                            YELLOW
                        } else {
                            DIM
                        }),
                    );
                    ui.label(
                        RichText::new(format!("{} → {}", py_g(row.old_radius), m.radius.map_or("–".to_string(), py_g)))
                            .monospace()
                            .color(DIM),
                    );
                    if row.known {
                        ui.label(RichText::new(format!("Zeile {}", m.line)).monospace().color(DIM));
                    } else {
                        ui.label(RichText::new("nicht in der Werkzeugtabelle").monospace().color(ORANGE));
                    }
                    ui.end_row();
                }
            });
        });
        ui.checkbox(&mut app.lib.cam.take_radius, "auch den Radius übernehmen (Ø = 2·R)");
        ui.horizontal(|ui| {
            if ui.add(screen_key("Längen übernehmen")).clicked() {
                cam(app, CamAction::ApplyMeasured);
            }
            if ui.add(screen_key("Verwerfen")).clicked() {
                cam(app, CamAction::DiscardMeasured);
            }
        });
    });
}

fn write_box(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "4 · Zurück nach CamCraft", |ui| {
        let Some(link) = app.cam_link() else {
            ui.label(RichText::new("Erst eine CamCraft-Datei einlesen und übernehmen (Schritt 1).").color(DIM));
            return;
        };
        ui.label(
            RichText::new(format!(
                "Grundlage: {}  (eingelesen {})",
                link.source,
                link.imported_at.replace('T', " ").get(..16).unwrap_or("")
            ))
            .monospace()
            .color(TEXT),
        );
        ui.label(
            RichText::new(
                "Es entsteht eine NEUE CamCraft-Datei: alles bleibt wie exportiert, nur die gemessenen Längen (und auf \
                 Wunsch Ø) der Werkzeugtabelle werden eingetragen. Werkzeuge ohne gemessene Länge bleiben unverändert.",
            )
            .color(DIM),
        );
        let current = app.lib.cam.options.length;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Länge L eintragen als").monospace().color(DIM));
            egui::ComboBox::from_id_salt("cam-target").selected_text(current.label()).width(440.0).show_ui(ui, |ui| {
                for target in LengthTarget::ALL {
                    if ui.selectable_label(current == target, target.label()).clicked() && current != target {
                        cam(app, CamAction::SetTarget(target));
                    }
                }
            });
        });
        ui.label(
            RichText::new(
                "Die Bedeutung der CamCraft-Felder ist aus den Exportdateien abgeleitet und nicht verifiziert – \
                 vor dem ersten Rückschreiben an einem Werkzeug in CamCraft prüfen.",
            )
            .size(11.5)
            .color(ORANGE),
        );
        ui.checkbox(&mut app.lib.cam.options.diameter, "auch den Durchmesser der Werkzeugtabelle eintragen");
        ui.checkbox(
            &mut app.lib.cam.options.add_holder,
            "fehlende Halterangaben in CamCraft ergänzen (Halter und Ausspannlänge A aus DeckelLink)",
        );
        ui.horizontal(|ui| {
            if ui.add(screen_key("Vorschau")).clicked() {
                cam(app, CamAction::PreviewBack);
            }
            if ui.add(screen_key("CamCraft-Datei schreiben …")).clicked() {
                let mut dialog =
                    rfd::FileDialog::new().add_filter("CamCraft", &["camtools"]).set_file_name(app.cam_default_name());
                if let Some(dir) = Path::new(&link.source).parent().filter(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(path) = dialog.save_file() {
                    cam(app, CamAction::Write(path));
                }
            }
        });
        match app.lib.cam.write_preview.clone() {
            None => {}
            Some(Err(err)) => {
                ui.label(RichText::new(err).color(RED));
            }
            Some(Ok(wb)) => {
                if wb.changes.is_empty() {
                    ui.label(RichText::new("Keine Änderungen gegenüber der CamCraft-Datei.").color(DIM));
                }
                egui::Grid::new("cam-changes").num_columns(4).striped(true).spacing([16.0, 3.0]).show(ui, |ui| {
                    if !wb.changes.is_empty() {
                        head(ui, &["T", "Werkzeug", "Feld", "bisher → neu"]);
                    }
                    for c in &wb.changes {
                        ui.label(RichText::new(c.number.to_string()).monospace().color(TEXT));
                        ui.label(RichText::new(&c.name).monospace().color(DIM));
                        ui.label(RichText::new(&c.field).monospace().color(TEXT));
                        ui.label(RichText::new(format!("{} → {}", py_g(c.old), py_g(c.new))).monospace().color(YELLOW));
                        ui.end_row();
                    }
                });
                for skipped in &wb.skipped {
                    ui.label(RichText::new(format!("! {skipped}")).color(ORANGE));
                }
            }
        }
    });
}
