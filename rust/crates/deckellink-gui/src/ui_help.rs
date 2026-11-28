//! Drawing of the page "Fehlerhilfe" (guided troubleshooting, own table of control messages).

use egui::{Color32, RichText, ScrollArea, Ui, Vec2};

use deckellink_core::troubleshoot::{self, FALLBACK, START};

use crate::app::{Action, DeckelApp};
use crate::help_app::{HelpAction, HelpTab};
use crate::theme::{hardware_key, message, mono_bold, screen_box, screen_key, Tone, DIM, SCREEN_FIELD, TEXT, YELLOW};

fn help(app: &mut DeckelApp, action: HelpAction) {
    app.push(Action::Help(action));
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        for (tab, label) in [(HelpTab::Guide, "GEFÜHRTE STÖRUNGSSUCHE"), (HelpTab::Messages, "STEUERUNGSMELDUNGEN")] {
            let selected = app.help.tab == tab;
            let button =
                egui::Button::new(RichText::new(label).monospace().color(if selected { Color32::BLACK } else { TEXT }))
                    .fill(if selected { YELLOW } else { SCREEN_FIELD });
            if ui.add(button).clicked() {
                help(app, HelpAction::Tab(tab));
            }
        }
    });
    ui.add_space(8.0);
    match app.help.tab {
        HelpTab::Guide => guide(app, ui),
        HelpTab::Messages => messages(app, ui),
    }
}

fn guide(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(node) = troubleshoot::node(app.help.current()) else {
        help(app, HelpAction::Restart);
        return;
    };
    // path of the answers given so far
    if app.help.path.len() > 1 {
        let trail: Vec<String> =
            app.help.path.iter().filter_map(|id| troubleshoot::node(id)).map(|n| n.title.to_string()).collect();
        ui.label(RichText::new(trail.join("  ›  ")).monospace().size(11.5).color(DIM));
        ui.add_space(4.0);
    }
    if node.is_solution() {
        message(ui, Tone::Info, node.title, |ui| {
            for (index, step) in node.steps.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(mono_bold(format!("{}.", index + 1), 13.0).color(YELLOW));
                    ui.label(RichText::new(*step).color(TEXT));
                });
            }
        });
        if !node.actions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for action in &node.actions {
                    if ui.add(screen_key(action.label())).clicked() {
                        help(app, HelpAction::Jump(*action));
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.label(RichText::new(FALLBACK).size(12.0).color(DIM));
    } else {
        screen_box(ui, node.title, |ui| {
            if !node.text.is_empty() {
                ui.label(RichText::new(node.text).color(DIM));
                ui.add_space(6.0);
            }
            let width = ui.available_width().min(760.0);
            for (label, next) in &node.answers {
                if hardware_key(ui, Vec2::new(width, 34.0), "", label, false, true, None).clicked() {
                    help(app, HelpAction::Answer(next));
                }
                ui.add_space(2.0);
            }
        });
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(app.help.path.len() > 1, screen_key("Zurück")).clicked() {
            help(app, HelpAction::Back);
        }
        if ui.add_enabled(app.help.current() != START, screen_key("Neu beginnen")).clicked() {
            help(app, HelpAction::Restart);
        }
    });
}

fn messages(app: &mut DeckelApp, ui: &mut Ui) {
    message(ui, Tone::Warn, "Eigene Einträge – keine Herstellerangaben", |ui| {
        ui.label(
            "Die Meldungen der DIALOG 11 sind in den vorliegenden Unterlagen nicht aufgelistet. Tragen Sie hier ein, \
             was an der Steuerung erscheint (Nummer, Text) und ergänzen Sie Ursache und Abhilfe, sobald sie geklärt \
             sind. Vor jedem Speichern wird eine Sicherung angelegt.",
        );
    });
    if let Some((ok, text)) = app.help.status.clone() {
        message(ui, if ok { Tone::Ok } else { Tone::Error }, &text, |_| {});
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Suchen:").monospace().color(DIM));
        ui.add(
            egui::TextEdit::singleline(&mut app.help.query).hint_text("Nummer, Text, Ursache …").desired_width(280.0),
        );
        let visible = app.help.visible_rows().len();
        ui.label(RichText::new(format!("{visible} von {} Einträgen", app.help.rows.len())).monospace().color(DIM));
        if app.help.dirty {
            ui.label(RichText::new("ungespeicherte Änderungen").monospace().color(YELLOW));
        }
    });
    ui.add_space(6.0);
    let visible = app.help.visible_rows();
    let mut remove = None;
    let mut changed = false;
    ScrollArea::both().id_salt("machine-messages").auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("message-grid").num_columns(6).spacing([6.0, 4.0]).striped(true).show(ui, |ui| {
            for title in ["Nr.", "Meldungstext", "Ursache", "Abhilfe", "Bemerkung", ""] {
                ui.label(RichText::new(title).monospace().color(YELLOW));
            }
            ui.end_row();
            for index in visible {
                let Some(row) = app.help.rows.get_mut(index) else { continue };
                let cells: [(&mut String, f32); 5] = [
                    (&mut row.number, 60.0),
                    (&mut row.text, 220.0),
                    (&mut row.cause, 200.0),
                    (&mut row.remedy, 220.0),
                    (&mut row.note, 140.0),
                ];
                for (cell, width) in cells {
                    let response = ui.add_sized(
                        [width, 44.0],
                        egui::TextEdit::multiline(cell).font(egui::TextStyle::Monospace).desired_rows(2),
                    );
                    changed |= response.changed();
                }
                if ui.add(screen_key("entf.")).clicked() {
                    remove = Some(index);
                }
                ui.end_row();
            }
        });
    });
    if changed {
        app.help.dirty = true;
    }
    if let Some(index) = remove {
        help(app, HelpAction::MessageRemove(index));
    }
    if app.help.rows.is_empty() {
        ui.label(
            RichText::new("Noch keine Einträge. F1 MELDUNG HINZUFÜGEN legt eine Zeile an.").monospace().color(DIM),
        );
    }
}
