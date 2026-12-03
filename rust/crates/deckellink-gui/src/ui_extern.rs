//! Page "DNC extern" (see [`crate::extern_app`]).

use egui::{RichText, ScrollArea, Ui};

use deckellink_core::transfer::dnc_extern::ExternJob;

use crate::app::{Action, DeckelApp};
use crate::extern_app::{ExternAction, ExternKind};
use crate::theme::{message, screen_box, screen_key, Tone, CYAN, DIM, GREEN, ORANGE, RED};

fn act(app: &mut DeckelApp, action: ExternAction) {
    app.push(Action::Extern(action));
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Bedienung an der DIALOG 11", |ui| {
        ui.label(
            "An der CNC DNC-Betrieb „DNC extern“ wählen (Gerät 6, LSV2 9600 7E1). Die Steuerung wartet dann auf \
             Aufträge des PCs. Hier jeden Auftrag einzeln auslösen und bestätigen.",
        );
        ui.label(
            RichText::new(
                "Laut Steuerungshandbuch 3 gibt es nur Datenaufträge: Inhaltsverzeichnis, Programm holen, Programm \
                 senden, Programm löschen. DeckelLink startet nie ein Programm. Maschinenparameter werden nie über \
                 DNC extern gelesen oder geändert. Kennung „  %10“ (zwei Leerzeichen) wie bei DNC lokal – an der FP2A \
                 noch nicht geprüft.",
            )
            .color(DIM),
        );
        if !app.profile.protocol.is_lsv2() {
            message(ui, Tone::Warn, "Kein LSV2-Profil", |ui| {
                ui.label("Unter Einstellungen das Profil „DIALOG 11 – DNC/LSV2 9600 7E1 (Gerät 6)“ wählen.");
            });
        }
    });
    if let Some((ok, text)) = app.ext.status.clone() {
        message(ui, if ok { Tone::Ok } else { Tone::Error }, if ok { "Erledigt" } else { "Hinweis" }, |ui| {
            ui.label(text);
        });
    }
    let idle = !app.busy();
    screen_box(ui, "Auftrag", |ui| {
        ui.horizontal(|ui| {
            ui.label("Programm %");
            let mut name = app.ext.name.clone();
            if ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0).hint_text("10 oder TT")).changed() {
                act(app, ExternAction::SetName(name));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, kind) in [
                ("F1 Inhaltsverzeichnis", ExternKind::Directory),
                ("F2 Programm holen", ExternKind::Fetch),
                ("F3 Geladene Datei senden", ExternKind::Send),
                ("F4 Programm löschen", ExternKind::Delete),
                ("F5 Programmstruktur", ExternKind::Structure),
            ] {
                if ui.add_enabled(idle, screen_key(label)).clicked() {
                    act(app, ExternAction::Prepare(kind));
                }
            }
        });
        if let Some(program) = &app.program {
            ui.label(
                RichText::new(format!("Geladene Datei (Seite „Senden PC → CNC“): {}", program.path.display()))
                    .color(DIM),
            );
        }
    });
    if let Some(job) = app.ext.pending.clone() {
        confirm_box(app, ui, &job);
    }
    if !app.ext.names.is_empty() {
        screen_box(ui, "Programme in der Steuerung", |ui| {
            ui.horizontal_wrapped(|ui| {
                for name in app.ext.names.clone() {
                    let selected = app.ext.name == name;
                    if ui.selectable_label(selected, RichText::new(format!("%{name}")).monospace()).clicked() {
                        act(app, ExternAction::SetName(name));
                    }
                }
            });
        });
    }
    if !app.ext.directory.is_empty() {
        screen_box(ui, "Empfangener Text (unverändert)", |ui| {
            ScrollArea::vertical().id_salt("ext-dir").max_height(240.0).show(ui, |ui| {
                ui.label(RichText::new(app.ext.directory.clone()).monospace().color(CYAN));
            });
        });
    }
}

fn confirm_box(app: &mut DeckelApp, ui: &mut Ui, job: &ExternJob) {
    let (tone, title, text) = match job {
        ExternJob::Send { name, data } => (
            Tone::Warn,
            "Senden bestätigen",
            format!(
                "Die geladene Datei wird als %{name} in die Steuerung übertragen ({} Bytes). Dateiköpfe werden auf \
                 %{name} angepasst, die Originaldatei bleibt unverändert. Ist %{name} schon vorhanden, lehnt die \
                 Steuerung ab (kein Überschreiben).",
                data.len()
            ),
        ),
        ExternJob::Delete(name) => (
            Tone::Error,
            "LÖSCHEN in der Steuerung",
            format!(
                "%{name} wird zuerst geholt und als Sicherung gespeichert. Nur wenn die Sicherung vollständig \
                 gespeichert ist, sendet DeckelLink den Löschauftrag. Zum Bestätigen {name} eintippen."
            ),
        ),
        other => (Tone::Info, "Auftrag bestätigen", format!("{} – jetzt ausführen?", other.label())),
    };
    message(ui, tone, title, |ui| {
        ui.label(text);
        if matches!(job, ExternJob::Delete(_)) {
            ui.add(egui::TextEdit::singleline(&mut app.ext.typed).desired_width(120.0).hint_text("Programmnummer"));
        }
        ui.horizontal(|ui| {
            let label = match job {
                ExternJob::Delete(_) => RichText::new("Sichern und löschen").color(RED),
                ExternJob::Send { .. } => RichText::new("Jetzt senden").color(ORANGE),
                _ => RichText::new("Ausführen").color(GREEN),
            };
            if ui.button(label).clicked() {
                act(app, ExternAction::Confirm);
            }
            if ui.button("Abbrechen").clicked() {
                act(app, ExternAction::Discard);
            }
        });
    });
}
