//! Page "CNC-Dateien" (DNC extern): file manager, control left, PC right (see
//! [`crate::extern_app`]).

use egui::{RichText, ScrollArea, Ui};

use deckellink_core::appdata::d11_label;
use deckellink_core::transfer::dnc_extern::{IdentChoice, IdentStyle, DEFAULT_PAUSE_S};

use crate::app::{Action, DeckelApp};
use crate::extern_app::{version_label, CompareState, ExternAction, ExternDialog};
use crate::logic::{format_bytes, format_duration};
use crate::net_app::NetAction;
use crate::theme::{message, screen_box, screen_key, Tone, CYAN, DIM, GREEN, ORANGE, RED, TEXT, YELLOW};

fn act(app: &mut DeckelApp, action: ExternAction) {
    app.push(Action::Extern(action));
}

fn label_of(name: &str) -> String {
    d11_label(name).replace('_', " ")
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    if app.ext.pc_files.is_empty() && app.ext.pc_dir.is_none() {
        app.refresh_pc();
        app.ext.pc_dir = Some(app.pc_dir());
    }
    if !app.profile.protocol.is_lsv2() {
        message(ui, Tone::Warn, "Kein LSV2-Profil", |ui| {
            ui.label("Unter Einstellungen das Profil „DIALOG 11 – DNC/LSV2 9600 7E1 (Gerät 6)“ wählen.");
        });
    }
    if app.ext.dialog.is_some() {
        dialog(app, ui);
    }
    if let Some((ok, text)) = app.ext.status.clone() {
        let busy = app.busy();
        message(
            ui,
            if busy {
                Tone::Info
            } else if ok {
                Tone::Ok
            } else {
                Tone::Error
            },
            if busy {
                "Läuft"
            } else if ok {
                "Erledigt"
            } else {
                "Hinweis"
            },
            |ui| {
                ui.label(text);
                if busy {
                    job_progress(app, ui);
                }
            },
        );
    }
    let idle = !app.busy() && app.ext.dialog.is_none();
    ui.columns(2, |cols| {
        if let [left, right] = cols {
            cnc_panel(app, left, idle);
            pc_panel(app, right, idle);
        }
    });
    history_box(app, ui);
    if let Some((title, text)) = app.ext.preview.clone() {
        screen_box(ui, &format!("Ansicht: {title}"), |ui| {
            ScrollArea::vertical().id_salt("ext-preview").max_height(320.0).show(ui, |ui| {
                ui.label(RichText::new(text).monospace().color(TEXT));
            });
        });
    }
    egui::CollapsingHeader::new("Details für die Fehlersuche").id_salt("ext-debug").show(ui, |ui| {
        ident_choice(app, ui);
        ui.label(RichText::new("Schritte des letzten Auftrags:").color(DIM));
        for step in &app.ext.steps {
            ui.label(RichText::new(step).monospace().color(DIM));
        }
        if !app.ext.raw_directory.is_empty() {
            ui.label(RichText::new("Inhaltsverzeichnis wie empfangen:").color(DIM));
            ui.label(RichText::new(app.ext.raw_directory.clone()).monospace().color(CYAN));
        }
    });
}

fn compare_color(state: Option<CompareState>) -> egui::Color32 {
    match state {
        Some(CompareState::Same) => GREEN,
        Some(CompareState::Different) => ORANGE,
        Some(CompareState::OnlyCnc) => CYAN,
        Some(CompareState::OnlyPc) => YELLOW,
        None => TEXT,
    }
}

/// Stored versions of a program and the differences between two of them.
fn history_box(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(h) = app.ext.history.clone() else { return };
    screen_box(ui, &format!("Verlauf %{} – {} Fassungen", h.name, h.versions.len()), |ui| {
        let (mut old, mut new) = (h.old, h.new);
        let pick = |ui: &mut Ui, id: &str, value: &mut usize| {
            let current = h.versions.get(*value).map(version_label).unwrap_or_default();
            egui::ComboBox::from_id_salt(id.to_string()).width(420.0).selected_text(current).show_ui(ui, |ui| {
                for (i, v) in h.versions.iter().enumerate() {
                    ui.selectable_value(value, i, version_label(v));
                }
            });
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Älter:").color(DIM));
            pick(ui, "hist-old", &mut old);
            ui.label(RichText::new("Neuer:").color(DIM));
            pick(ui, "hist-new", &mut new);
            if ui.button("Schließen").clicked() {
                act(app, ExternAction::CloseHistory);
            }
        });
        if (old, new) != (h.old, h.new) {
            act(app, ExternAction::HistoryPick { old, new });
        }
        if h.versions.len() < 2 {
            ui.label(RichText::new("Nur eine Fassung gespeichert – noch nichts zu vergleichen.").color(DIM));
        } else if h.diff.is_empty() {
            ui.label(RichText::new("Kein Unterschied im Programmtext.").color(GREEN));
        }
        ScrollArea::vertical().id_salt("hist-diff").max_height(320.0).show(ui, |ui| {
            for line in &h.diff {
                let color = if line.starts_with("+++") || line.starts_with("---") {
                    DIM
                } else if line.starts_with('+') {
                    GREEN
                } else if line.starts_with('-') {
                    RED
                } else if line.starts_with("@@") {
                    CYAN
                } else {
                    TEXT
                };
                ui.label(RichText::new(line).monospace().color(color));
            }
        });
    });
}

/// Spelling of the program identification (unverified): automatic search when reading, or
/// fixed by the operator.
fn ident_choice(app: &mut DeckelApp, ui: &mut Ui) {
    let current = app.ext.options.ident;
    let text = if current.confirmed {
        current.style.label()
    } else {
        format!("automatisch (zuerst {})", current.style.label())
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Schreibweise der Programmkennung:").color(DIM));
        egui::ComboBox::from_id_salt("ext-ident").selected_text(text).show_ui(ui, |ui| {
            if ui.selectable_label(!current.confirmed, "automatisch suchen (beim Holen)").clicked() {
                app.ext.options.ident = IdentChoice::default();
            }
            for style in IdentStyle::ALL {
                let chosen = current.confirmed && current.style == style;
                if ui.selectable_label(chosen, style.label()).clicked() {
                    app.ext.options.ident = IdentChoice { style, confirmed: true };
                }
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Pause vor jedem Auftrag:").color(DIM));
        ui.add(egui::DragValue::new(&mut app.ext.options.pause_s).range(0.0..=30.0).speed(0.1).suffix(" s"));
        if ui.small_button(format!("Standard ({DEFAULT_PAUSE_S} s)")).clicked() {
            app.ext.options.pause_s = DEFAULT_PAUSE_S;
        }
    });
    ui.label(
        RichText::new(
            "Folgt ein Auftrag zu schnell auf den vorigen, beantwortet die Steuerung den vorigen noch einmal \
             (beobachtet 03.12.2026). Noch nicht an der FP2A geprüft. „Automatisch“ probiert beim Holen alle Schreibweisen, \
             bis die Steuerung eine annimmt (nur Lesen, nichts wird verändert).",
        )
        .color(DIM),
    );
}

/// Progress of the running job (sending: bytes, lines, remaining time; fetching: bytes).
fn job_progress(app: &DeckelApp, ui: &mut Ui) {
    if let Some(p) = &app.ext.sent {
        crate::ui::progress_bar(ui, p.percent());
        #[allow(clippy::cast_precision_loss)]
        let remaining = (p.elapsed_s > 1.0 && p.bytes_done > 0)
            .then(|| (p.bytes_total.saturating_sub(p.bytes_done)) as f64 * p.elapsed_s / p.bytes_done as f64);
        let mut text = format!(
            "{} von {}  |  Zeile {} von {}  |  {}",
            format_bytes(p.bytes_done),
            format_bytes(p.bytes_total),
            p.current_line,
            p.total_lines,
            format_duration(p.elapsed_s)
        );
        if let Some(r) = remaining {
            text.push_str(&format!("  |  noch etwa {}", format_duration(r)));
        }
        ui.label(RichText::new(text).monospace().color(TEXT));
    } else if let Some((bytes, elapsed)) = app.ext.received {
        ui.label(
            RichText::new(format!("{} empfangen  |  {}", format_bytes(bytes), format_duration(elapsed)))
                .monospace()
                .color(TEXT),
        );
    } else {
        ui.label(RichText::new("Warte auf die Steuerung …").color(DIM));
    }
}

fn cnc_panel(app: &mut DeckelApp, ui: &mut Ui, idle: bool) {
    screen_box(ui, "Steuerung (DNC extern)", |ui| {
        ui.label(
            RichText::new("An der CNC den DNC-Betrieb „DNC extern“ wählen (Gerät 6). Doppelklick = holen und ansehen.")
                .color(DIM),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(idle, screen_key("⟳ Aktualisieren")).clicked() {
                act(app, ExternAction::Refresh);
            }
            if ui
                .add_enabled(idle, screen_key("Mit PC vergleichen"))
                .on_hover_text(
                    "Holt alle Programme (Nur Lesen, als Sicherung gespeichert) und vergleicht sie mit dem PC-Ordner \
                     rechts: gleich / abweichend / nur Steuerung / nur PC.",
                )
                .clicked()
            {
                act(app, ExternAction::Compare);
            }
            if ui
                .add_enabled(idle, screen_key("Alles sichern"))
                .on_hover_text(
                    "Holt jedes Programm aus dem Inhaltsverzeichnis und die Werkzeugtabelle einzeln in einen \
                     neuen Ordner backups/CNC_Sicherung_<Zeit>. Nur Lesen.",
                )
                .clicked()
            {
                act(app, ExternAction::BackupAll);
            }
            if ui
                .add_enabled(idle, screen_key("Steuerung freigeben"))
                .on_hover_text(
                    "Hängt die Steuerung in einer Übertragung (z. B. Verzeichnis zeigt Programmdaten), \
                     beendet DeckelLink sie mit T BD. Am Speicher der Steuerung wird nichts verändert.",
                )
                .clicked()
            {
                act(app, ExternAction::Release);
            }
        });
        ui.separator();
        if !app.ext.cnc_loaded {
            ui.label(RichText::new("Noch nicht gelesen – „Aktualisieren“ drücken.").color(DIM));
        }
        ScrollArea::vertical().id_salt("ext-cnc").max_height(380.0).show(ui, |ui| {
            for name in app.ext.cnc.clone() {
                let selected = app.ext.selected_cnc.as_deref() == Some(name.as_str());
                let icon = if name == "TT" { "🔧" } else { "📄" };
                let badge = app.ext.compare.get(&name).map(|s| format!("   [{}]", s.label())).unwrap_or_default();
                let info = app.ext.cnc_info.get(&name).cloned().unwrap_or_default();
                let title = if info.comment.is_empty() { label_of(&name) } else { info.comment.clone() };
                let date = if info.date.is_empty() { String::new() } else { format!("   {}", info.date) };
                let text = RichText::new(format!("{icon}  %{name}   {title}{date}{badge}"))
                    .monospace()
                    .color(compare_color(app.ext.compare.get(&name).copied()));
                let row = ui.selectable_label(selected, text).on_hover_text(format!(
                    "{}\nKommentar: {}\nDatum: {}\nGröße (Kopf): {}\nKennzeichen: {}",
                    label_of(&name),
                    if info.comment.is_empty() { "–" } else { info.comment.as_str() },
                    if info.date.is_empty() { "–" } else { info.date.as_str() },
                    info.size.map_or_else(|| "–".to_string(), |n| format!("{n} Bytes")),
                    if info.flags.trim_matches('_').is_empty() { "–" } else { info.flags.as_str() },
                ));
                if row.clicked() {
                    act(app, ExternAction::SelectCnc(name.clone()));
                }
                if row.double_clicked() && idle {
                    act(app, ExternAction::Fetch(name.clone()));
                }
                row.context_menu(|ui| {
                    if ui.add_enabled(idle, egui::Button::new("Holen → PC")).clicked() {
                        act(app, ExternAction::Fetch(name.clone()));
                        ui.close();
                    }
                    if ui.add_enabled(idle, egui::Button::new("Programmstruktur anzeigen")).clicked() {
                        act(app, ExternAction::Structure(name.clone()));
                        ui.close();
                    }
                    if ui.button("Verlauf / Unterschiede").clicked() {
                        act(app, ExternAction::History(name.clone()));
                        ui.close();
                    }
                    let program = name.bytes().all(|b| b.is_ascii_digit());
                    if ui.add_enabled(idle && program, egui::Button::new("Kopieren …")).clicked() {
                        act(app, ExternAction::AskCopy(name.clone()));
                        ui.close();
                    }
                    if ui.add_enabled(idle && program, egui::Button::new("Umbenennen …")).clicked() {
                        act(app, ExternAction::AskRename(name.clone()));
                        ui.close();
                    }
                    if ui
                        .add_enabled(idle && program, egui::Button::new(RichText::new("Löschen …").color(RED)))
                        .clicked()
                    {
                        act(app, ExternAction::AskDelete(name.clone()));
                        ui.close();
                    }
                });
            }
        });
        ui.separator();
        let selected = app.ext.selected_cnc.clone();
        let program = selected.as_deref().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(idle && selected.is_some(), screen_key("Holen → PC")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::Fetch(n));
                }
            }
            if ui.add_enabled(idle && selected.is_some(), screen_key("Struktur")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::Structure(n));
                }
            }
            if ui.add_enabled(selected.is_some(), screen_key("Verlauf")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::History(n));
                }
            }
            if ui.add_enabled(idle && program, screen_key("Kopieren")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::AskCopy(n));
                }
            }
            if ui.add_enabled(idle && program, screen_key("Umbenennen")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::AskRename(n));
                }
            }
            if ui.add_enabled(idle && program, screen_key("Löschen")).clicked() {
                if let Some(n) = selected.clone() {
                    act(app, ExternAction::AskDelete(n));
                }
            }
        });
    });
}

fn net(app: &mut DeckelApp, action: NetAction) {
    act(app, ExternAction::Net(action));
}

fn pc_panel(app: &mut DeckelApp, ui: &mut Ui, idle: bool) {
    ui.horizontal(|ui| {
        if ui.selectable_label(!app.ext.net.show, RichText::new("  PC (lokal)  ").strong()).clicked() {
            net(app, NetAction::Show(false));
        }
        if ui.selectable_label(app.ext.net.show, RichText::new("  Netzwerk  ").strong()).clicked() {
            net(app, NetAction::Show(true));
        }
    });
    if let Some((ok, text)) = app.ext.net.status.clone() {
        ui.label(RichText::new(text).color(if ok { GREEN } else { RED }));
    }
    if app.ext.net.show {
        net_panel(app, ui);
        return;
    }
    screen_box(ui, "PC", |ui| {
        ui.label(RichText::new(app.pc_dir().display().to_string()).monospace().color(DIM));
        ui.horizontal_wrapped(|ui| {
            if ui.add(screen_key("Ordner …")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_directory(app.pc_dir()).pick_folder() {
                    act(app, ExternAction::SetPcDir(dir));
                }
            }
            if ui.add(screen_key("⟳")).clicked() {
                act(app, ExternAction::RefreshPc);
            }
        });
        ui.separator();
        ScrollArea::vertical().id_salt("ext-pc").max_height(380.0).show(ui, |ui| {
            if app.ext.pc_files.is_empty() {
                ui.label(RichText::new("Keine NC-Dateien in diesem Ordner.").color(DIM));
            }
            for file in app.ext.pc_files.clone() {
                let selected = app.ext.selected_pc.as_ref() == Some(&file.path);
                let program = file.program.as_ref().map(|p| format!("  %{p}")).unwrap_or_default();
                let program =
                    if file.comment.is_empty() { program } else { format!("{program}  „{}“", file.comment) };
                let state = file.program.as_ref().and_then(|p| app.ext.compare.get(p).copied());
                let badge = state.map(|s| format!("   [{}]", s.label())).unwrap_or_default();
                let text =
                    RichText::new(format!("🗎  {}{program}   {} B   {}{badge}", file.name, file.size, file.modified))
                        .monospace()
                        .color(compare_color(state));
                let row = ui
                    .horizontal(|ui| {
                        let mut marked = app.ext.marked.contains(&file.path);
                        if ui.checkbox(&mut marked, "").on_hover_text("Zum gemeinsamen Senden ankreuzen").changed() {
                            act(app, ExternAction::ToggleMark(file.path.clone()));
                        }
                        ui.selectable_label(selected, text)
                    })
                    .inner;
                if row.clicked() {
                    act(app, ExternAction::SelectPc(file.path.clone()));
                }
                if row.double_clicked() && idle {
                    act(app, ExternAction::AskSend(file.path.clone()));
                }
                row.context_menu(|ui| {
                    if ui.add_enabled(idle, egui::Button::new("← An Steuerung senden …")).clicked() {
                        act(app, ExternAction::AskSend(file.path.clone()));
                        ui.close();
                    }
                    if ui.add_enabled(idle, egui::Button::new("Auf Seite „Senden PC → CNC“ öffnen")).clicked() {
                        act(app, ExternAction::OpenOnSendPage(file.path.clone()));
                        ui.close();
                    }
                    if let Some(p) = file.program.clone() {
                        if ui.button("Verlauf / Unterschiede").clicked() {
                            act(app, ExternAction::History(p));
                            ui.close();
                        }
                    }
                });
            }
        });
        ui.separator();
        let selected = app.ext.selected_pc.clone();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(idle && selected.is_some(), screen_key("← An Steuerung senden")).clicked() {
                if let Some(p) = selected.clone() {
                    act(app, ExternAction::AskSend(p));
                }
            }
            let marked = app.ext.marked.len();
            if ui.add_enabled(idle && marked > 0, screen_key(&format!("← Angekreuzte senden ({marked})"))).clicked() {
                act(app, ExternAction::AskSendMany);
            }
            if ui.add_enabled(idle && selected.is_some(), screen_key("Öffnen (Prüfen / Simulieren)")).clicked() {
                if let Some(p) = selected.clone() {
                    act(app, ExternAction::OpenOnSendPage(p));
                }
            }
        });
        let has_net = app.net_dir().is_some();
        let free = has_net && !app.ext.net.busy;
        ui.horizontal_wrapped(|ui| {
            let marked = app.ext.marked.len();
            if ui
                .add_enabled(free && marked > 0, screen_key(&format!("→ Angekreuzte ins Netzwerk ({marked})")))
                .clicked()
            {
                net(app, NetAction::Upload { all: false });
            }
            let folder = app.pc_dir().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if ui
                .add_enabled(free, screen_key("→ Ganzen Ordner ins Netzwerk"))
                .on_hover_text(format!("Alle Dateien dieses Ordners in den Netzwerkordner, Unterordner „{folder}“"))
                .clicked()
            {
                net(app, NetAction::Upload { all: true });
            }
            if !has_net {
                ui.label(RichText::new("Netzwerkordner unter Einstellungen festlegen.").color(DIM));
            }
        });
    });
}

fn net_panel(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "NETZWERK", |ui| {
        let dir = app.net_dir();
        ui.label(
            RichText::new(
                dir.as_ref().map_or_else(|| "(kein Netzwerkordner eingestellt)".into(), |d| d.display().to_string()),
            )
            .monospace()
            .color(DIM),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.add(screen_key("Ordner …")).clicked() {
                let mut picker = rfd::FileDialog::new();
                if let Some(d) = &dir {
                    picker = picker.set_directory(d);
                }
                if let Some(d) = picker.pick_folder() {
                    net(app, NetAction::SetDir(d));
                }
            }
            if ui.add_enabled(dir.is_some(), screen_key("⟳")).clicked() {
                net(app, NetAction::Refresh);
            }
            if app.ext.net.busy {
                ui.spinner();
            }
        });
        ui.separator();
        ScrollArea::vertical().id_salt("ext-net").max_height(380.0).show(ui, |ui| {
            if app.ext.net.files.is_empty() {
                ui.label(RichText::new("Keine NC-Dateien in diesem Ordner.").color(DIM));
            }
            for file in app.ext.net.files.clone() {
                let program = file.program.as_ref().map(|p| format!("  %{p}")).unwrap_or_default();
                let comment = if file.comment.is_empty() { String::new() } else { format!("  „{}“", file.comment) };
                ui.horizontal(|ui| {
                    let mut marked = app.ext.net.marked.contains(&file.path);
                    if ui.checkbox(&mut marked, "").changed() {
                        net(app, NetAction::ToggleMark(file.path.clone()));
                    }
                    ui.label(
                        RichText::new(format!(
                            "🗎  {}{program}{comment}   {} B   {}",
                            file.name, file.size, file.modified
                        ))
                        .monospace(),
                    );
                });
            }
        });
        ui.separator();
        let free = dir.is_some() && !app.ext.net.busy;
        ui.horizontal_wrapped(|ui| {
            let marked = app.ext.net.marked.len();
            if ui.add_enabled(free && marked > 0, screen_key(&format!("← Angekreuzte auf den PC ({marked})"))).clicked()
            {
                net(app, NetAction::Download { all: false });
            }
            if ui.add_enabled(free && !app.ext.net.files.is_empty(), screen_key("← Alle auf den PC")).clicked() {
                net(app, NetAction::Download { all: true });
            }
        });
        ui.label(
            RichText::new(format!(
                "Ziel auf dem PC: {}. Vorhandene Dateien werden nie überschrieben: gleiche werden übersprungen, \
                 geänderte bekommen einen neuen Namen. Zum Senden an die Steuerung die Datei zuerst auf den PC holen.",
                app.pc_dir().display()
            ))
            .color(DIM),
        );
    });
}

pub fn dialog(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(mut dialog) = app.ext.dialog.clone() else { return };
    let existing = app.ext.cnc.clone();
    let (tone, title) = match &dialog {
        ExternDialog::Send { .. } => (Tone::Warn, "An die Steuerung senden"),
        ExternDialog::Copy { .. } => (Tone::Warn, "In der Steuerung kopieren"),
        ExternDialog::Rename { .. } => (Tone::Error, "In der Steuerung umbenennen"),
        ExternDialog::Delete { .. } => (Tone::Error, "In der Steuerung LÖSCHEN"),
        ExternDialog::WriteTools { .. } => (Tone::Error, "Werkzeugtabelle in die Steuerung schreiben"),
        ExternDialog::SendMany { .. } => (Tone::Warn, "Mehrere Dateien an die Steuerung senden"),
    };
    message(ui, tone, title, |ui| {
        match &mut dialog {
            ExternDialog::Send { path, to } => {
                ui.label(format!("Datei: {}", path.display()));
                ui.horizontal(|ui| {
                    ui.label("als Programm %");
                    ui.add(egui::TextEdit::singleline(to).desired_width(90.0));
                });
                if existing.iter().any(|n| n == to.as_str()) {
                    ui.label(
                        RichText::new(format!(
                            "%{to} gibt es schon – die Steuerung überschreibt nicht. Andere Nummer wählen oder %{to} \
                             vorher löschen/umbenennen."
                        ))
                        .color(ORANGE),
                    );
                }
                ui.label(
                    RichText::new(
                        "Die Datei wird geprüft und aufbereitet; Programmkopf und Prüfsummen werden an die Nummer \
                         angepasst. Die Originaldatei bleibt unverändert.",
                    )
                    .color(DIM),
                );
            }
            ExternDialog::SendMany { items } => {
                egui::Grid::new("send-many").num_columns(4).spacing([12.0, 4.0]).show(ui, |ui| {
                    for (path, to) in items.iter_mut() {
                        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        ui.label(RichText::new(file).monospace());
                        ui.label("als %");
                        // fixed size: inside the grid a desired width alone was squeezed to one character
                        ui.add_sized([110.0, 26.0], egui::TextEdit::singleline(to));
                        if existing.iter().any(|n| n == to.as_str()) {
                            ui.label(RichText::new("gibt es schon – wird nicht überschrieben").color(ORANGE));
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                ui.label(
                    RichText::new(
                        "Die Dateien werden nacheinander geprüft, an die Nummer angepasst, gesendet und zur Kontrolle \
                         zurückgelesen. Die Originaldateien bleiben unverändert.",
                    )
                    .color(DIM),
                );
            }
            ExternDialog::Copy { from, to } => {
                ui.horizontal(|ui| {
                    ui.label(format!("%{from} kopieren nach %"));
                    ui.add(egui::TextEdit::singleline(to).desired_width(90.0));
                });
                ui.label(
                    RichText::new("DeckelLink holt das Programm, sendet es unter der neuen Nummer und liest es zur Kontrolle zurück.")
                        .color(DIM),
                );
            }
            ExternDialog::Rename { from, to, typed } => {
                ui.horizontal(|ui| {
                    ui.label(format!("%{from} umbenennen in %"));
                    ui.add(egui::TextEdit::singleline(to).desired_width(90.0));
                });
                ui.label(
                    "Ablauf: Sicherung holen und speichern → unter neuer Nummer senden → zurücklesen und vergleichen → \
                     erst dann die alte Nummer löschen.",
                );
                ui.horizontal(|ui| {
                    ui.label(format!("Zum Bestätigen {from} eintippen:"));
                    ui.add(egui::TextEdit::singleline(typed).desired_width(90.0));
                });
            }
            ExternDialog::Delete { name, typed } => {
                ui.label(format!(
                    "%{name} wird zuerst geholt und als Sicherung gespeichert (Ordner backups/dnc_extern). Nur wenn \
                     die Sicherung vollständig ist, wird gelöscht."
                ));
                ui.horizontal(|ui| {
                    ui.label(format!("Zum Bestätigen {name} eintippen:"));
                    ui.add(egui::TextEdit::singleline(typed).desired_width(90.0));
                });
            }
            ExternDialog::WriteTools { data, typed } => {
                ui.label(
                    "Die Werkzeugdaten der Steuerung (Längen, Radien) werden durch die Werte von DeckelLink ersetzt. \
                     Ablauf: %TT sichern → alte Tabelle löschen → neue senden → zurücklesen und vergleichen. Wird die \
                     neue Tabelle nicht angenommen, schreibt DeckelLink die Sicherung zurück.",
                );
                ui.label(RichText::new("Werte vor der Bearbeitung an der Maschine kontrollieren!").color(RED));
                egui::CollapsingHeader::new("Neue Werkzeugtabelle ansehen").id_salt("tt-new").show(ui, |ui| {
                    ui.label(RichText::new(crate::extern_app::readable(data)).monospace().color(CYAN));
                });
                ui.horizontal(|ui| {
                    ui.label("Zum Bestätigen TT eintippen:");
                    ui.add(egui::TextEdit::singleline(typed).desired_width(90.0));
                });
            }
        }
        ui.horizontal(|ui| {
            let (text, color) = match &dialog {
                ExternDialog::Delete { .. } => ("Sichern und löschen", RED),
                ExternDialog::Rename { .. } => ("Umbenennen", RED),
                ExternDialog::WriteTools { .. } => ("Werkzeugtabelle schreiben", RED),
                ExternDialog::Send { .. } => ("Jetzt senden", ORANGE),
                ExternDialog::SendMany { .. } => ("Alle senden", ORANGE),
                ExternDialog::Copy { .. } => ("Kopieren", GREEN),
            };
            if ui.button(RichText::new(text).color(color)).clicked() {
                act(app, ExternAction::Confirm);
            }
            if ui.button("Abbrechen").clicked() {
                act(app, ExternAction::Discard);
            }
        });
    });
    // keep what the operator typed
    if app.ext.dialog.is_some() {
        app.ext.dialog = Some(dialog);
    }
}

/// Tools page: comparison with the tool table `%TT` of the control (DNC extern).
pub fn tools_sync_box(app: &mut DeckelApp, ui: &mut Ui) {
    use deckellink_core::toolsync::SyncState;
    if matches!(app.ext.dialog, Some(ExternDialog::WriteTools { .. })) {
        dialog(app, ui);
    }
    egui::CollapsingHeader::new(RichText::new("Abgleich mit der Steuerung (DNC extern)").color(YELLOW))
        .id_salt("tools-sync")
        .default_open(app.ext.tools.is_some())
        .show(ui, |ui| {
            let idle = !app.busy() && app.ext.dialog.is_none();
            ui.label(
                RichText::new(
                    "An der CNC „DNC extern“ wählen. „Von CNC lesen“ holt die Werkzeugtabelle %TT und vergleicht sie \
                     mit DeckelLink. Übernehmen ändert nur DeckelLink (danach F4 speichern); „In CNC schreiben“ \
                     ersetzt %TT in der Steuerung (mit Sicherung, Bestätigung und Kontrolle).",
                )
                .color(DIM),
            );
            if let Some((ok, text)) = app.ext.status.clone() {
                ui.label(RichText::new(text).color(if ok { GREEN } else { ORANGE }));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(idle, screen_key("Von CNC lesen")).clicked() {
                    act(app, ExternAction::ToolsRead);
                }
                let has = app.ext.tools.is_some();
                if ui.add_enabled(idle && has, screen_key("CNC → DeckelLink übernehmen")).clicked() {
                    act(app, ExternAction::ToolsTakeOver);
                }
                if ui
                    .add_enabled(idle && !app.lib.tools.is_empty(), screen_key("DeckelLink → in CNC schreiben …"))
                    .clicked()
                {
                    act(app, ExternAction::ToolsAskWrite);
                }
            });
            egui::CollapsingHeader::new(RichText::new("Was bedeuten die Werte einer Werkzeugzeile?").color(CYAN))
                .id_salt("tool-fields")
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Bezeichnungen wie auf der Werkzeugseite der Steuerung, z. B. \
                             T2 I/M:M R2 L110.112 (FRAESER) FE20 FEU200 FZ300 FZU200 S3000 X1 Y2 Z3",
                        )
                        .color(DIM),
                    );
                    egui::Grid::new("tool-field-legend").num_columns(3).spacing([16.0, 2.0]).show(ui, |ui| {
                        for (code, label, unit) in deckellink_core::toolsync::TOOL_FIELDS {
                            ui.label(
                                RichText::new(if code == "T" { "T / TT" } else { code }).monospace().color(YELLOW),
                            );
                            ui.label(label);
                            ui.label(RichText::new(unit).color(DIM));
                            ui.end_row();
                        }
                        ui.label(RichText::new("( … )").monospace().color(YELLOW));
                        ui.label("Kommentar / Name");
                        ui.label("");
                        ui.end_row();
                    });
                    ui.label(
                        RichText::new(
                            "Übernehmen und Schreiben betreffen alle Werte. Werte, die 0 sind, lässt DeckelLink \
                             beim Schreiben weg, so wie die Steuerung es tut (M/I, R, L und S stehen immer da). \
                             Unbekannte Angaben in einer Zeile bleiben unverändert.",
                        )
                        .color(DIM),
                    );
                });
            let Some((file, rows)) = app.ext.tools.clone() else { return };
            let lines = deckellink_core::toolsync::tool_lines(&file);
            egui::Grid::new("tools-sync-grid").num_columns(4).striped(true).spacing([16.0, 3.0]).show(ui, |ui| {
                for title in ["T", "Steuerung", "DeckelLink", "Abgleich"] {
                    ui.label(RichText::new(title).monospace().color(YELLOW));
                }
                ui.end_row();
                for row in &rows {
                    ui.label(RichText::new(row.number.to_string()).monospace().color(TEXT));
                    let line = lines.iter().find(|l| l.number == row.number);
                    let cnc = match (row.cnc.as_ref(), line) {
                        (Some(_), Some(l)) => format!("{} {}", l.short(), l.comment),
                        (Some(c), None) => format!(
                            "R{} L{} {}",
                            c.radius.map_or("?".into(), deckellink_core::tooldb::fmt_number),
                            c.length.map_or("?".into(), deckellink_core::tooldb::fmt_number),
                            c.name.clone().unwrap_or_default()
                        ),
                        _ => "–".to_string(),
                    };
                    let details = line.map(|l| {
                        let mut text = format!("Werkzeug T{}", l.number);
                        if !l.comment.is_empty() {
                            text.push_str(&format!("\nKommentar: {}", l.comment));
                        }
                        for (_, label, value) in &l.fields {
                            text.push_str(&format!("\n{label}: {value}"));
                        }
                        text
                    });
                    let pc = row.pc.as_ref().map_or("–".to_string(), |t| {
                        format!(
                            "R{} L{} {}",
                            deckellink_core::tooldb::fmt_number(t.radius()),
                            deckellink_core::tooldb::fmt_number(t.length),
                            t.name
                        )
                    });
                    let cell = ui.label(RichText::new(cnc).monospace().color(DIM));
                    if let Some(details) = details {
                        cell.on_hover_text(details);
                    }
                    ui.label(RichText::new(pc).monospace().color(DIM));
                    let (text, color) = match &row.state {
                        SyncState::Same => ("gleich".to_string(), GREEN),
                        SyncState::Different(d) => (d.join(", "), ORANGE),
                        SyncState::OnlyCnc => ("nur in der Steuerung".to_string(), CYAN),
                        SyncState::OnlyPc => ("nur in DeckelLink".to_string(), YELLOW),
                    };
                    ui.label(RichText::new(text).monospace().color(color));
                    ui.end_row();
                }
            });
        });
}
