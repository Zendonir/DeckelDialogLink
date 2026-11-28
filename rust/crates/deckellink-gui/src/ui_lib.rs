//! Drawing of the page "Programmverwaltung" (inside the dark screen; actions on F1-F8).

use egui::{Color32, RichText, ScrollArea, Sense, Ui, Vec2};

use deckellink_core::library::EntryKind;
use deckellink_core::tooldb::PLACEHOLDERS;

use crate::app::{Action, DeckelApp};
use deckellink_core::proginfo::ReleaseStatus;
use deckellink_core::textdiff::Change;
use deckellink_core::toolusage::LifeState;

use crate::lib_app::{tool_check_text, LibAction};
use crate::prog_app::{side_by_side, DetailTab};
use crate::theme::{message, screen_box, screen_key, Tone, CYAN, DIM, GREEN, ORANGE, RED, TEXT, YELLOW};

fn lib(app: &mut DeckelApp, action: LibAction) {
    app.push(Action::Lib(action));
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    ui.label(
        RichText::new(
            "Programme, Makros und Werkzeugdateien auf dem PC verwalten. Jede Änderung legt eine neue Version an, \
             Löschen verschiebt in den Papierkorb. An die Maschine geht eine Datei nur über die Seite Übertragen mit \
             der üblichen Bestätigung.",
        )
        .color(DIM),
    );
    ui.add_space(6.0);
    programs(app, ui);
}

/// Page "Werkzeuge": tool table and tool file template.
pub fn tools_page(app: &mut DeckelApp, ui: &mut Ui) {
    status_line(ui, &app.lib.tool_status.clone());
    crate::ui_tools::page(app, ui);
}

pub(crate) fn status_line(ui: &mut Ui, status: &Option<(bool, String)>) {
    if let Some((ok, text)) = status {
        message(ui, if *ok { Tone::Ok } else { Tone::Error }, text, |_| {});
    }
}

fn programs(app: &mut DeckelApp, ui: &mut Ui) {
    status_line(ui, &app.lib.status.clone());
    status_line(ui, &app.prog.status.clone());
    let width = ui.available_width();
    let list_width = (width * 0.48).max(320.0);
    let height = ui.available_height().max(300.0);
    ui.horizontal_top(|ui| {
        let column = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(Vec2::new(list_width, height), column, |ui| {
            ui.set_width(list_width);
            entry_list(app, ui);
        });
        let detail_width = (ui.available_width()).max(260.0);
        ui.allocate_ui_with_layout(Vec2::new(detail_width, height), column, |ui| {
            ui.set_width(detail_width);
            entry_detail(app, ui);
        });
    });
}

pub fn status_color(status: ReleaseStatus) -> Color32 {
    match status {
        ReleaseStatus::Draft => ORANGE,
        ReleaseStatus::Proven => CYAN,
        ReleaseStatus::Released => GREEN,
    }
}

fn search_bar(app: &mut DeckelApp, ui: &mut Ui) {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Suche").monospace().color(DIM));
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut app.prog.query)
                    .hint_text("Name, Kunde, Teil, Werkstoff, Schlagwort, T5 …")
                    .desired_width(260.0),
            )
            .changed();
        let label = app.prog.status_filter.map_or("alle Status", ReleaseStatus::label);
        egui::ComboBox::from_id_salt("lib-status-filter").selected_text(label).width(120.0).show_ui(ui, |ui| {
            changed |= ui.selectable_value(&mut app.prog.status_filter, None, "alle Status").changed();
            for status in ReleaseStatus::ALL {
                changed |= ui.selectable_value(&mut app.prog.status_filter, Some(status), status.label()).changed();
            }
        });
        changed |= ui.checkbox(&mut app.prog.search_content, "im Programmtext").changed();
    });
    if changed {
        lib(app, LibAction::Search);
    }
}

fn entry_list(app: &mut DeckelApp, ui: &mut Ui) {
    let title = if app.prog.visible.len() == app.lib.entries.len() {
        format!("Programmverwaltung ({} Einträge)", app.lib.entries.len())
    } else {
        format!("Programmverwaltung ({} von {} Einträgen)", app.prog.visible.len(), app.lib.entries.len())
    };
    screen_box(ui, &title, |ui| {
        search_bar(app, ui);
        if app.lib.entries.is_empty() {
            ui.label(RichText::new("Noch keine Einträge. F1 IMPORTIEREN übernimmt Dateien.").monospace().color(DIM));
            return;
        }
        let mut clicked = None;
        ScrollArea::both().id_salt("lib-list").auto_shrink([false, true]).max_height(520.0).show(ui, |ui| {
            egui::Grid::new("lib-entries").num_columns(6).spacing([12.0, 3.0]).striped(true).show(ui, |ui| {
                for title in ["Name", "Art", "Nr.", "Status", "Werkzeuge", "Zuletzt gesendet"] {
                    ui.label(RichText::new(title).monospace().color(YELLOW));
                }
                ui.end_row();
                for entry in app.lib.entries.iter().filter(|e| app.prog.visible.contains(&e.id)) {
                    let info = app.prog.infos.get(&entry.id).cloned().unwrap_or_default();
                    let selected = app.lib.selected.as_deref() == Some(entry.id.as_str());
                    let name = RichText::new(&entry.name).monospace();
                    let name =
                        if selected { name.color(Color32::BLACK).background_color(YELLOW) } else { name.color(TEXT) };
                    let mut hover = Vec::new();
                    for (key, value) in
                        [("Kunde", &info.customer), ("Teil", &info.part_number), ("Werkstoff", &info.material)]
                    {
                        if !value.is_empty() {
                            hover.push(format!("{key}: {value}"));
                        }
                    }
                    if !info.tags.is_empty() {
                        hover.push(format!("Schlagworte: {}", info.tags.join(", ")));
                    }
                    let response = ui.add(egui::Label::new(name).sense(Sense::click()));
                    let response = if hover.is_empty() { response } else { response.on_hover_text(hover.join("\n")) };
                    if response.clicked() {
                        clicked = Some(entry.id.clone());
                    }
                    ui.label(RichText::new(entry.kind.label()).monospace().color(DIM));
                    ui.label(RichText::new(&entry.number).monospace().color(TEXT));
                    let status = info.effective_status(&entry.sha256);
                    ui.label(RichText::new(status.label()).monospace().color(status_color(status)));
                    ui.label(RichText::new(entry.tools.join(" ")).monospace().color(TEXT));
                    let sent = if entry.last_sent_at.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "{} ({})",
                            entry.last_sent_at.replace('T', " ").get(..16).unwrap_or(""),
                            entry.last_sent_mode
                        )
                    };
                    ui.label(RichText::new(sent).monospace().color(DIM));
                    ui.end_row();
                }
            });
        });
        if let Some(id) = clicked {
            lib(app, LibAction::Select(id));
        }
    });
}

fn entry_detail(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(entry) = app.lib.selected_entry().cloned() else {
        screen_box(ui, "Eintrag", |ui| {
            ui.label(RichText::new("Links einen Eintrag wählen.").monospace().color(DIM));
        });
        return;
    };
    ui.horizontal(|ui| {
        for (tab, label) in [
            (DetailTab::Info, "Angaben".to_string()),
            (DetailTab::Setup, "Einrichteblatt".to_string()),
            (DetailTab::Versions, format!("Versionen ({})", app.lib.versions.len())),
        ] {
            let text = RichText::new(label).monospace().size(15.0);
            if ui.selectable_label(app.prog.detail == tab, text).clicked() {
                lib(app, LibAction::Detail(tab));
            }
        }
    });
    ui.add_space(4.0);
    match app.prog.detail {
        DetailTab::Info => info_tab(app, ui, &entry),
        DetailTab::Setup => setup_tab(app, ui, &entry),
        DetailTab::Versions => versions_tab(app, ui),
    }
}

fn info_tab(app: &mut DeckelApp, ui: &mut Ui, entry: &deckellink_core::library::LibraryEntry) {
    screen_box(ui, "Angaben", |ui| {
        let label = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).monospace().color(DIM));
        };
        egui::Grid::new("lib-meta").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            label(ui, "Name:");
            ui.add(egui::TextEdit::singleline(&mut app.lib.name).desired_width(300.0));
            ui.end_row();
            label(ui, "Art:");
            let current = app.lib.kind.unwrap_or(entry.kind);
            egui::ComboBox::from_id_salt("lib-kind").selected_text(current.label()).show_ui(ui, |ui| {
                for kind in EntryKind::ALL {
                    if ui.selectable_label(current == kind, kind.label()).clicked() {
                        app.lib.kind = Some(kind);
                    }
                }
            });
            ui.end_row();
            label(ui, "Nummer:");
            ui.add(
                egui::TextEdit::singleline(&mut app.lib.number)
                    .hint_text("Programmnummer an der Steuerung, z. B. 17")
                    .desired_width(300.0),
            );
            ui.end_row();
            label(ui, "Beschreibung:");
            ui.add(egui::TextEdit::singleline(&mut app.lib.description).desired_width(300.0));
            ui.end_row();
            let info = &mut app.prog.info_edit;
            label(ui, "Kunde:");
            ui.add(egui::TextEdit::singleline(&mut info.customer).desired_width(300.0));
            ui.end_row();
            label(ui, "Teilenummer:");
            ui.add(egui::TextEdit::singleline(&mut info.part_number).desired_width(300.0));
            ui.end_row();
            label(ui, "Werkstoff:");
            ui.add(egui::TextEdit::singleline(&mut info.material).desired_width(300.0));
            ui.end_row();
            label(ui, "Schlagworte:");
            ui.add(
                egui::TextEdit::singleline(&mut app.prog.tags_text)
                    .hint_text("durch Komma getrennt")
                    .desired_width(300.0),
            );
            ui.end_row();
            let info = &mut app.prog.info_edit;
            label(ui, "Freigabe:");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("lib-status")
                    .selected_text(RichText::new(info.status.label()).color(status_color(info.status)))
                    .show_ui(ui, |ui| {
                        for status in ReleaseStatus::ALL {
                            ui.selectable_value(&mut info.status, status, status.label());
                        }
                    });
                if !info.status_at.is_empty() {
                    ui.label(
                        RichText::new(format!("seit {}", info.status_at.replace('T', " ").get(..16).unwrap_or("")))
                            .monospace()
                            .color(DIM),
                    );
                }
            });
            ui.end_row();
            label(ui, "Freigabe-Notiz:");
            ui.add(egui::TextEdit::singleline(&mut info.status_note).desired_width(300.0));
            ui.end_row();
        });
        ui.label(
            RichText::new(
                "Eine Freigabe gilt für genau diesen Programmstand – nach einer neuen Version gilt das Programm wieder \
                 als Entwurf.",
            )
            .size(11.5)
            .color(DIM),
        );
        if ui.add(screen_key("Angaben speichern")).clicked() {
            lib(app, LibAction::SaveMeta);
        }
        ui.add_space(4.0);
        let (ok, text) = tool_check_text(entry, &app.tool_db.tools);
        ui.add(egui::Label::new(RichText::new(text).monospace().color(if ok { GREEN } else { ORANGE })).wrap());
        ui.label(
            RichText::new(format!(
                "Datei {}  |  geändert {}  |  SHA-256 {}",
                entry.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                entry.updated_at.replace('T', " ").get(..19).unwrap_or(""),
                entry.sha256.get(..16).unwrap_or("")
            ))
            .monospace()
            .size(11.5)
            .color(DIM),
        );
    });
    screen_box(ui, "Inhalt", |ui| {
        ScrollArea::both().id_salt("lib-preview").max_height(220.0).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(&app.lib.preview).monospace().color(TEXT)).extend());
        });
    });
}

fn setup_tab(app: &mut DeckelApp, ui: &mut Ui, entry: &deckellink_core::library::LibraryEntry) {
    screen_box(ui, "Aufspannung", |ui| {
        let setup = &mut app.prog.info_edit.setup;
        egui::Grid::new("setup-sheet").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            for (label, value, hint) in [
                ("Nullpunkt:", &mut setup.zero_point, "z. B. Mitte Bohrung, Oberkante Rohteil"),
                ("Spannmittel:", &mut setup.clamping, "z. B. Schraubstock 125, Backen 2"),
                ("Rohteil:", &mut setup.blank, "z. B. 100 x 60 x 25, AlMg3"),
            ] {
                ui.label(RichText::new(label).monospace().color(DIM));
                ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(380.0));
                ui.end_row();
            }
            ui.label(RichText::new("Bemerkungen:").monospace().color(DIM));
            ui.add(egui::TextEdit::multiline(&mut setup.notes).desired_rows(3).desired_width(380.0));
            ui.end_row();
        });
        ui.horizontal(|ui| {
            if ui.add(screen_key("Speichern")).clicked() {
                lib(app, LibAction::SaveMeta);
            }
            if ui
                .add(screen_key("Drucken (HTML)"))
                .on_hover_text("Einrichteblatt mit Rüstliste und Fotos im Browser öffnen")
                .clicked()
            {
                lib(app, LibAction::ExportSetupSheet { open: true });
            }
        });
    });
    screen_box(ui, "Rüstliste", |ui| {
        let tools = app.setup_tools(entry);
        if tools.is_empty() {
            ui.label(RichText::new("Keine Werkzeugaufrufe im Programm.").color(DIM));
        }
        egui::Grid::new("setup-tools").num_columns(6).striped(true).spacing([12.0, 3.0]).show(ui, |ui| {
            for title in ["T", "Art", "Ø mm", "L mm", "Halter", "Standzeit"] {
                ui.label(RichText::new(title).monospace().color(YELLOW));
            }
            ui.end_row();
            for tool in &tools {
                ui.label(RichText::new(&tool.label).monospace().color(TEXT));
                if tool.known {
                    ui.label(RichText::new(&tool.kind).monospace().color(TEXT));
                    ui.label(RichText::new(deckellink_core::sim::py_g(tool.diameter)).monospace().color(TEXT));
                    ui.label(
                        RichText::new(if tool.length > 0.0 {
                            deckellink_core::sim::py_g(tool.length)
                        } else {
                            "-".into()
                        })
                        .monospace()
                        .color(TEXT),
                    );
                    ui.label(RichText::new(&tool.holder).monospace().color(DIM));
                    let color = match tool.life {
                        LifeState::Exceeded => RED,
                        LifeState::Warn => ORANGE,
                        _ => DIM,
                    };
                    ui.label(RichText::new(&tool.life_text).monospace().color(color));
                } else {
                    ui.label(RichText::new("nicht in der Werkzeugtabelle").monospace().color(RED));
                    for _ in 0..4 {
                        ui.label("");
                    }
                }
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Gefertigt:").monospace().color(DIM));
            ui.add(egui::DragValue::new(&mut app.prog.book_qty).range(1..=10_000).suffix(" Stück"));
            let busy = app.prog.booking.is_some();
            if ui
                .add_enabled(!busy, egui::Button::new("auf Standzeit buchen"))
                .on_hover_text("Schnittzeiten aus der Simulation × Stückzahl auf die Werkzeuge buchen")
                .clicked()
            {
                lib(app, LibAction::Book(app.prog.book_qty));
            }
            if busy {
                ui.spinner();
            }
        });
    });
    let photos = app.prog.info_edit.setup.photos.clone();
    screen_box(ui, &format!("Fotos ({})", photos.len()), |ui| {
        if ui.add(screen_key("Foto hinzufügen …")).clicked() {
            if let Some(path) = rfd::FileDialog::new().add_filter("Bilder", &["png", "jpg", "jpeg"]).pick_file() {
                lib(app, LibAction::AddPhoto(path));
            }
        }
        let dir = app.info_store.photo_dir(&entry.id);
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for name in &photos {
                ui.vertical(|ui| {
                    let path = dir.join(name);
                    let uri = format!("file://{}", path.to_string_lossy().replace('\\', "/"));
                    ui.add(
                        egui::Image::new(uri)
                            .fit_to_exact_size(Vec2::new(260.0, 190.0))
                            .maintain_aspect_ratio(true)
                            .corner_radius(4.0),
                    );
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).monospace().size(11.5).color(DIM));
                        if ui.small_button("öffnen").clicked() {
                            lib(app, LibAction::OpenPath(path.clone()));
                        }
                        if ui.small_button("entfernen").clicked() {
                            remove = Some(name.clone());
                        }
                    });
                });
            }
        });
        if let Some(name) = remove {
            lib(app, LibAction::RemovePhoto(name));
        }
    });
}

fn versions_tab(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Frühere Versionen (neueste zuerst)", |ui| {
        if app.lib.versions.is_empty() {
            ui.label(RichText::new("keine").monospace().color(DIM));
        }
        let mut restore = None;
        let mut compare = None;
        ScrollArea::vertical().id_salt("lib-versions").max_height(160.0).show(ui, |ui| {
            for path in &app.lib.versions {
                ui.horizontal(|ui| {
                    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(RichText::new(stem).monospace().color(TEXT));
                    if ui.add(screen_key("vergleichen")).on_hover_text("Mit dem aktuellen Stand vergleichen").clicked()
                    {
                        compare = Some(path.clone());
                    }
                    if ui.add(screen_key("wiederherstellen")).on_hover_text("Als neue Version übernehmen").clicked() {
                        restore = Some(path.clone());
                    }
                });
            }
        });
        if let Some(path) = restore {
            lib(app, LibAction::RestoreVersion(path));
        }
        if let Some(path) = compare {
            lib(app, LibAction::Compare(Some(path)));
        }
    });
    let Some((title, result)) = app.prog.compare.clone() else { return };
    screen_box(ui, &format!("Vergleich: {title}"), |ui| match result {
        Err(err) => {
            ui.label(RichText::new(err).color(ORANGE));
        }
        Ok(comparison) => {
            ui.label(
                RichText::new(format!(
                    "{} Zeile(n) entfernt (rot, links), {} hinzugefügt/geändert (grün, rechts)",
                    comparison.removed, comparison.added
                ))
                .monospace()
                .color(DIM),
            );
            let rows = side_by_side(&comparison);
            let half = (ui.available_width() / 2.0 - 8.0).max(160.0);
            let row_height = 17.0;
            ScrollArea::both().id_salt("lib-compare").max_height(420.0).show_rows(
                ui,
                row_height,
                rows.len(),
                |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (old_no, old_text, new_no, new_text, change) in rows.get(range).unwrap_or_default() {
                        let differs = *change != Change::Same;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (number, text, color) in [
                                (old_no, old_text, Color32::from_rgb(0x5c, 0x1f, 0x24)),
                                (new_no, new_text, Color32::from_rgb(0x1d, 0x4a, 0x2a)),
                            ] {
                                let line = format!("{:>5} {}", number.map(|n| n.to_string()).unwrap_or_default(), text);
                                let mut rich = RichText::new(line).monospace().size(12.5).color(TEXT);
                                if differs && number.is_some() {
                                    rich = rich.background_color(color);
                                }
                                ui.allocate_ui_with_layout(
                                    Vec2::new(half, row_height),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_width(half);
                                        ui.add(egui::Label::new(rich).truncate());
                                    },
                                );
                            }
                        });
                    }
                },
            );
        }
    });
}

/// Tool file template (format of the control unknown, not verified).
pub fn tool_template(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Werkzeugdatei für die Steuerung (Vorlage, NICHT verifiziert)", |ui| {
        message(ui, Tone::Warn, "Format der DIALOG 11 nicht bekannt", |ui| {
            ui.label(format!(
                "Empfohlen: Werkzeugdatei an der Steuerung ausgeben, auf der Seite Empfangen aufnehmen und hier als \
                 „Werkzeugdatei“ importieren. Diese Datei kann unverändert zurückgesendet werden. Eine Vorlage nur nach \
                 diesem Muster einrichten. Platzhalter: {}",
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
    });
    if ui.add(screen_key("Vorlage speichern")).clicked() {
        lib(app, LibAction::TemplateSave);
    }
}

/// Confirmation before moving an entry into the recycle bin.
pub fn delete_dialog(app: &mut DeckelApp, ui: &mut Ui) {
    crate::ui::dialog_title(ui, "In Papierkorb");
    let name = app.lib.selected_entry().map(|e| e.name.clone()).unwrap_or_default();
    ui.label(format!(
        "'{name}' in den Papierkorb verschieben?\n(Ordner 'deleted' in der Programmverwaltung, nichts wird endgültig \
         gelöscht.)"
    ));
    let (cancel, confirm) = crate::ui::dialog_keys(ui, "ABBRUCH", "IN PAPIERKORB", true, None);
    if cancel {
        app.push(Action::CloseDialog);
    } else if confirm {
        lib(app, LibAction::ConfirmDelete);
    }
}
