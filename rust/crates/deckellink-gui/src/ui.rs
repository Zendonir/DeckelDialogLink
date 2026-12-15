//! Drawing code. Records [`Action`]s; never performs I/O or long operations itself.
//!
//! Arrangement as in the Python version (menu bar, header, numbered keys on the left,
//! content, status bar), the content area built like the DIALOG 11 operator panel:
//! mode line on top of a dark screen, softkeys F1-F8 below it.

use egui::{Color32, RichText, ScrollArea, Ui, Vec2};

use deckellink_core::appdata::ConnectionKind;
use deckellink_core::error::UserFacingError;
use deckellink_core::model::VerificationStatus;
use deckellink_core::nc::{Finding, Severity};
use deckellink_core::parameters::fileformat::{check_checksums, decode_ascii};
use deckellink_core::parameters::names;
use deckellink_core::parameters::{ParameterDiff, PARAMETER_WRITE_NOTICE};
use deckellink_core::profile::safety_warnings;
use deckellink_core::transfer::{Direction, SendState};

use crate::app::{Action, DeckelApp, Dialog, Page, StatusKind};
use crate::applog::Level;
use crate::logic::{ascii_line, format_bytes, format_duration, hex_line, preview_text};
use crate::theme::{
    bold, fields, hardware_key, lamp, message, mode_banner, mode_line, mono_bold, nav_key, screen_box, screen_key, tag,
    Tone, CYAN, DIM, GREEN, HEADER, HEADER_DIM, HEADER_TEXT, HOUSING, HOUSING_DARK, KEY_TEXT, NAV, ORANGE, REAL_FILL,
    REAL_TEXT, RED, SCREEN, SIM_FILL, SIM_TEXT, TEXT, YELLOW,
};

pub const SAFETY_NOTICE: &str = "DeckelLink überträgt NC-Textdaten. Die Software prüft nicht, ob ein Programm \
geometrisch, technologisch oder maschinensicher ist. Prüfen Sie das Programm vollständig an der CNC und führen Sie \
den ersten Test ohne Werkstück beziehungsweise nach den betrieblichen Sicherheitsvorgaben durch.";
pub const SCOPE_NOTICE: &str = "DeckelLink überträgt ausschließlich Daten. Programmauswahl, Freigabe und Ausführung \
bleiben vollständig an der CNC-Steuerung. Es werden keine Zyklen gestartet, keine Achsen bewegt und keine \
Maschinenmodi umgeschaltet.";
pub const DRIP_FEED_NOTICE: &str = "NACHLADEBETRIEB: Die CNC arbeitet das Programm ab, während DeckelLink die Sätze \
nach Anforderung (Quittung) der Steuerung liefert. Den Programmstart nehmen Sie ausschließlich an der CNC vor. Ein \
Abbruch in DeckelLink, ein Kabel- oder PC-Fehler unterbricht nur die Datenzufuhr - die Maschine wird dadurch NICHT \
sicher angehalten. Halten Sie die Maschine bei Störungen an der Steuerung an. Der PC darf während des \
Nachladebetriebs nicht in den Energiesparmodus wechseln.";

/// Pages reachable via the numbered keys.
pub const NAV_PAGES: [Page; 9] = [
    Page::Extern,
    Page::Receive,
    Page::Transfer,
    Page::Programs,
    Page::Parameters,
    Page::Tools,
    Page::Terminal,
    Page::Settings,
    Page::Log,
];

/// Auxiliary functions below the page keys (label, page).
pub const AUX_PAGES: [(&str, Page); 4] = [
    ("GRAFIK", Page::Simulator),
    ("DIAGNOSE", Page::Diagnostics),
    ("INBETRIEBN.", Page::Commissioning),
    ("HILFE", Page::Help),
];

pub fn status_color(kind: StatusKind) -> Color32 {
    match kind {
        StatusKind::Ready => GREEN,
        StatusKind::Warning => ORANGE,
        StatusKind::Error => RED,
        StatusKind::Active => CYAN,
        StatusKind::Idle => DIM,
    }
}

fn severity_tone(severity: Severity) -> Tone {
    match severity {
        Severity::Error => Tone::Error,
        Severity::Warning => Tone::Warn,
        Severity::Info => Tone::Info,
    }
}

// ------------------------------------------------------------------ softkeys

/// Colour of a softkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStyle {
    Normal,
    /// Starts a transfer: yellow in simulation, dark red in real operation.
    Transfer,
    Cancel,
    /// Machine function the simulator does not reproduce (shows an explanation only).
    Unavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Softkey {
    pub label: String,
    pub action: Action,
    pub enabled: bool,
    pub style: KeyStyle,
}

fn key(label: &str, action: Action, enabled: bool) -> Option<Softkey> {
    Some(Softkey { label: label.into(), action, enabled, style: KeyStyle::Normal })
}

fn styled(label: &str, action: Action, enabled: bool, style: KeyStyle) -> Option<Softkey> {
    Some(Softkey { label: label.into(), action, enabled, style })
}

/// Softkeys F1-F8 of the current page.
pub fn softkeys(app: &DeckelApp) -> [Option<Softkey>; 8] {
    let idle = !app.busy();
    let cancel = styled("ABBRUCH", Action::Cancel, app.busy(), KeyStyle::Cancel);
    match app.page {
        Page::Transfer => {
            let gate = app.send_gate();
            [
                key("DATEI\nÖFFNEN", Action::OpenFileDialog, idle),
                key("PRÜFEN", Action::Recheck, idle && app.program.is_some()),
                key("EMPFANGENE\nDATEIEN", Action::Navigate(Page::Programs), true),
                key("EMPFANGEN\nCNC → PC", Action::Navigate(Page::Receive), true),
                styled("SENDEN\nPC → CNC", Action::RequestSend { drip_feed: false }, gate.allowed, KeyStyle::Transfer),
                if app.profile.protocol.is_lsv2() {
                    key("NACHLADE-\nBETRIEB", Action::RequestSend { drip_feed: true }, gate.allowed)
                } else {
                    None
                },
                key("SIMU-\nLIEREN", Action::SimulateProgram, idle && app.program.is_some()),
                cancel,
            ]
        }
        Page::Receive => {
            let stored = app.receive_summary.as_ref().and_then(|s| s.stored_path.clone());
            [
                styled("EMPFANGEN\nCNC → PC", Action::StartReceive, app.receive_gate().allowed, KeyStyle::Transfer),
                stored.map(|path| Softkey {
                    label: "ZUM SENDEN\nLADEN".into(),
                    action: Action::LoadArchived(path),
                    enabled: idle,
                    style: KeyStyle::Normal,
                }),
                key("EMPFANGENE\nDATEIEN", Action::Navigate(Page::Programs), true),
                key("MITSCHNITT", Action::Navigate(Page::Terminal), true),
                key("FORMAT\nMITLESEN", Action::StartFormatDetect, app.receive_gate().allowed),
                if app.dnc_active {
                    styled("DNC\nBEENDEN", Action::ToggleDnc, true, KeyStyle::Cancel)
                } else {
                    key("DNC-\nEMPFANG", Action::ToggleDnc, idle && app.profile.protocol.is_lsv2())
                },
                key("SENDEN\nPC → CNC", Action::Navigate(Page::Transfer), true),
                cancel,
            ]
        }
        Page::Extern => {
            use crate::extern_app::ExternAction as X;
            let free = idle && app.ext.dialog.is_none();
            let cnc = app.ext.selected_cnc.clone();
            let program = cnc.as_deref().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
            let pc = app.ext.selected_pc.clone();
            let with = |label: &str, action: Option<X>, enabled: bool| match action {
                Some(a) => key(label, Action::Extern(a), enabled),
                None => key(label, Action::Extern(X::Refresh), false),
            };
            [
                key("AKTUALI-\nSIEREN", Action::Extern(X::Refresh), free),
                with("HOLEN\nCNC → PC", cnc.clone().map(X::Fetch), free),
                with("SENDEN\nPC → CNC", pc.map(X::AskSend), free),
                with("KOPIEREN", cnc.clone().map(X::AskCopy), free && program),
                with("UMBE-\nNENNEN", cnc.clone().map(X::AskRename), free && program),
                with("LÖSCHEN", cnc.map(X::AskDelete), free && program),
                key("WERK-\nZEUGE", Action::Navigate(Page::Tools), true),
                cancel,
            ]
        }
        Page::Programs => {
            [key("AKTUALI-\nSIEREN", Action::RefreshArchive, true), None, None, None, None, None, None, None]
        }
        Page::Parameters => {
            let gate = app.parameter_gate();
            [
                styled("PARAMETER\nAUSLESEN", Action::ParamRead, app.receive_gate().allowed, KeyStyle::Transfer),
                key("DATEI\nWÄHLEN", Action::ParamOpenFileDialog, idle),
                styled("PARAMETER\nSCHREIBEN", Action::ParamRequestWrite, gate.allowed, KeyStyle::Transfer),
                None,
                None,
                None,
                None,
                cancel,
            ]
        }
        Page::Terminal => [
            styled("DEBUG\nSTARTEN", Action::StartCapture, app.receive_gate().allowed, KeyStyle::Transfer),
            key(if app.terminal_hex { "ANZEIGE\nASCII" } else { "ANZEIGE\nHEX" }, Action::ToggleHex, true),
            key("LEEREN", Action::ClearTerminal, true),
            key("ORDNER\nÖFFNEN", Action::OpenRawFolder, true),
            None,
            None,
            None,
            styled(if app.busy() { "STOPP" } else { "ABBRUCH" }, Action::Cancel, app.busy(), KeyStyle::Cancel),
        ],
        Page::Diagnostics => {
            let gate = app.receive_gate().allowed;
            [
                key("PORTS\nSUCHEN", Action::RefreshPorts, true),
                key("LOOPBACK-\nTEST", Action::StartLoopback, gate),
                key("FORMAT\nMITLESEN", Action::StartFormatDetect, gate),
                key("DIAGNOSE-\nPAKET", Action::ExportDiagnostics, true),
                None,
                None,
                None,
                cancel,
            ]
        }
        Page::Settings => {
            let builtin = app.store.is_builtin(&app.profile.id);
            [
                key("PORTS\nSUCHEN", Action::RefreshPorts, idle),
                None,
                key("PROFIL\nBEARBEITEN", Action::EditProfile, idle && app.extra.draft.is_none()),
                key("PROFIL\nKOPIEREN", Action::DuplicateProfile, idle),
                key("PROFIL\nLÖSCHEN", Action::RequestDeleteProfile, idle && !builtin),
                key("PROFIL\nEXPORT", Action::ExportProfileDialog, true),
                key("PROFIL\nIMPORT", Action::ImportProfileDialog, idle),
                None,
            ]
        }
        Page::Log => [
            key("ALLE", Action::LogFilter(Level::Debug), true),
            key("INFO", Action::LogFilter(Level::Info), true),
            key("WARNUNG", Action::LogFilter(Level::Warning), true),
            key("FEHLER", Action::LogFilter(Level::Error), true),
            None,
            None,
            None,
            None,
        ],
        Page::Commissioning => {
            let can_verify = app.extra.commissioning.as_ref().is_some_and(|r| r.can_mark_verified());
            [
                key("PROTOKOLL\nEXPORT", Action::CommExport, true),
                key("ALS VERI-\nFIZIERT", Action::CommRequestVerify, idle && can_verify),
                key("DIAGNOSE", Action::Navigate(Page::Diagnostics), true),
                key("HANDBUCH", Action::Navigate(Page::Help), true),
                None,
                None,
                None,
                None,
            ]
        }
        Page::Tools => tools_softkeys(app),
        Page::Simulator => {
            let mut keys: [Option<Softkey>; 8] = Default::default();
            if let Some(menu) = app.sim.menu() {
                for ((index, slot), item) in keys.iter_mut().enumerate().zip(menu.slots()) {
                    let Some(item) = item else { continue };
                    let code = if item.code.is_empty() || crate::sim_app::AUX_CODES.contains(&item.code) {
                        String::new()
                    } else {
                        format!("{}\n", item.code)
                    };
                    *slot = Some(Softkey {
                        label: format!("{code}{}", item.label),
                        action: Action::Sim(crate::sim_app::SimAction::Softkey(index + 1)),
                        enabled: true,
                        style: if item.available { KeyStyle::Normal } else { KeyStyle::Unavailable },
                    });
                }
            }
            keys
        }
        Page::Help => {
            let count = crate::ui_extra::HELP_DOCUMENTS.len();
            let current = app.extra.help_doc;
            [
                key("VORHERIGES\nKAPITEL", Action::HelpDoc(current.saturating_sub(1)), current > 0),
                key("NÄCHSTES\nKAPITEL", Action::HelpDoc(current + 1), current + 1 < count),
                None,
                None,
                None,
                None,
                None,
                None,
            ]
        }
    }
}

fn tools_softkeys(app: &DeckelApp) -> [Option<Softkey>; 8] {
    use crate::lib_app::LibAction;
    use crate::tool_app::{ToolAction, ToolsView};
    let t = |a: ToolAction| Action::Lib(LibAction::Tool(a));
    let has = app.lib.tool_selected.is_some();
    let (first, second, third) = match app.lib.tools_view {
        ToolsView::Tools => (
            key("WERKZEUG\nNEU", t(ToolAction::Add), true),
            key("KOPIEREN", t(ToolAction::Copy), has),
            key("ENTFERNEN", t(ToolAction::Remove), has),
        ),
        ToolsView::CamCraft => (None, None, None),
    };
    [
        first,
        second,
        third,
        key("SPEICHERN", t(ToolAction::Save), app.tools_dirty()),
        key("VERWERFEN", t(ToolAction::Reload), app.tools_dirty()),
        key("WZ-DATEI\nERZEUGEN", Action::Lib(LibAction::ToolExport), app.lib.template.configured()),
        match app.lib.tools_view {
            ToolsView::Tools => key("CAMCRAFT", t(ToolAction::View(ToolsView::CamCraft)), true),
            ToolsView::CamCraft => key("WERKZEUG-\nTABELLE", t(ToolAction::View(ToolsView::Tools)), true),
        },
        key("EMPFANGEN\nCNC → PC", Action::Navigate(Page::Receive), true),
    ]
}

const F_KEYS: [egui::Key; 8] = [
    egui::Key::F1,
    egui::Key::F2,
    egui::Key::F3,
    egui::Key::F4,
    egui::Key::F5,
    egui::Key::F6,
    egui::Key::F7,
    egui::Key::F8,
];

fn softkey_row(app: &mut DeckelApp, ui: &mut Ui) {
    let keys = softkeys(app);
    let gap = 8.0;
    let width = ((ui.available_width() - gap * 7.0) / 8.0).max(60.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (index, slot) in keys.iter().enumerate() {
            let number = format!("F{}", index + 1);
            match slot {
                Some(softkey) => {
                    let fill = match softkey.style {
                        KeyStyle::Transfer if app.simulation() => Some((SIM_FILL, SIM_TEXT)),
                        KeyStyle::Transfer => Some((REAL_FILL, REAL_TEXT)),
                        KeyStyle::Cancel => Some((Color32::from_rgb(0xb3, 0x26, 0x1e), Color32::WHITE)),
                        KeyStyle::Unavailable => {
                            Some((Color32::from_rgb(0xc9, 0xcf, 0xd4), Color32::from_rgb(0x5f, 0x68, 0x70)))
                        }
                        KeyStyle::Normal => None,
                    };
                    if hardware_key(ui, Vec2::new(width, 58.0), &number, &softkey.label, false, softkey.enabled, fill)
                        .clicked()
                    {
                        app.push(softkey.action.clone());
                    }
                }
                None => {
                    hardware_key(ui, Vec2::new(width, 58.0), &number, "", false, false, None);
                }
            }
        }
    });
}

/// F1-F8, Esc (cancel), Ctrl+1..8 (pages), Ctrl+O (open), Ctrl +/-/0 (font size). Not while a dialog is open.
fn keyboard(app: &mut DeckelApp, ctx: &egui::Context) {
    if app.dialog.is_some() || app.sim.dialog.is_some() {
        return;
    }
    let keys = softkeys(app);
    for (index, f_key) in F_KEYS.iter().enumerate() {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, *f_key)) {
            if let Some(Some(softkey)) = keys.get(index) {
                if softkey.enabled {
                    app.push(softkey.action.clone());
                }
            }
        }
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) && app.busy() {
        app.push(Action::Cancel);
    }
    let digits = [
        egui::Key::Num1,
        egui::Key::Num2,
        egui::Key::Num3,
        egui::Key::Num4,
        egui::Key::Num5,
        egui::Key::Num6,
        egui::Key::Num7,
        egui::Key::Num8,
        egui::Key::Num9,
    ];
    for (page, digit) in NAV_PAGES.iter().zip(digits) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, digit)) {
            app.push(Action::Navigate(*page));
        }
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) && !app.busy() {
        app.push(Action::OpenFileDialog);
    }
    if ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::Plus)
            || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals)
    }) {
        app.push(Action::FontScale(10));
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Minus)) {
        app.push(Action::FontScale(-10));
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num0)) {
        app.push(Action::FontScale(0));
    }
}

// ------------------------------------------------------------------ window

/// Whole window for one frame.
pub fn show(app: &mut DeckelApp, ui: &mut Ui) {
    keyboard(app, ui.ctx());
    egui::Panel::top("menu")
        .frame(egui::Frame::new().fill(HOUSING).inner_margin(egui::Margin::symmetric(6, 2)))
        .show(ui, |ui| menu_bar(app, ui));
    egui::Panel::top("header")
        .frame(egui::Frame::new().fill(HEADER).inner_margin(egui::Margin::symmetric(16, 10)))
        .show(ui, |ui| header(app, ui));
    egui::Panel::bottom("statusbar")
        .frame(egui::Frame::new().fill(HOUSING_DARK).inner_margin(egui::Margin::symmetric(12, 4)))
        .show(ui, |ui| statusbar(app, ui));
    egui::Panel::left("nav")
        .resizable(false)
        .exact_size(230.0)
        .frame(egui::Frame::new().fill(NAV).inner_margin(egui::Margin::symmetric(0, 8)))
        .show(ui, |ui| navigation(app, ui));
    egui::CentralPanel::default().frame(egui::Frame::new().fill(HOUSING).inner_margin(egui::Margin::same(12))).show(
        ui,
        |ui| {
            let softkey_height = 70.0;
            let screen_height = (ui.available_height() - softkey_height).max(200.0);
            ui.allocate_ui(Vec2::new(ui.available_width(), screen_height), |ui| screen(app, ui));
            ui.add_space(10.0);
            softkey_row(app, ui);
        },
    );
    dialogs(app, ui.ctx());
    standby_notice(app, ui.ctx());
    crate::ui_extra::dropped_files(app, ui.ctx());
}

/// Message window of the readiness (start, end and abort of a transfer the CNC started).
fn standby_notice(app: &mut DeckelApp, ctx: &egui::Context) {
    if app.dialog.is_some() {
        return;
    }
    let Some(notice) = app.standby.notice.clone() else { return };
    let modal = egui::Modal::new(egui::Id::unique("deckellink-standby-notice")).show(ctx, |ui| {
        ui.set_max_width(640.0);
        dialog_title(ui, &notice.title);
        let color = status_color(notice.kind);
        for line in &notice.lines {
            ui.label(RichText::new(line).size(15.0).color(color));
        }
        if notice.running {
            ui.add_space(6.0);
            let bytes = if app.standby.transfer { app.standby.bytes } else { app.param.received_bytes };
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("{} empfangen", format_bytes(bytes))).size(15.0));
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            let (cancel, _) = dialog_keys(ui, "ABBRUCH", "", false, None);
            if cancel {
                app.push(Action::Cancel);
            }
        } else if let Some(name) = &notice.requested {
            let (cancel, confirm) = dialog_keys(ui, "SCHLIESSEN", &format!("%{name} LADEN"), true, None);
            if confirm {
                app.push(Action::StandbyLoad(name.clone()));
            } else if cancel {
                app.push(Action::StandbyClose);
            }
        } else {
            let (cancel, confirm) = dialog_keys(ui, "SCHLIESSEN", "OK", true, None);
            if cancel || confirm {
                app.push(Action::StandbyClose);
            }
        }
    });
    if modal.should_close() && !notice.running {
        app.push(Action::StandbyClose);
    }
}

fn menu_bar(app: &mut DeckelApp, ui: &mut Ui) {
    let idle = !app.busy();
    egui::MenuBar::new().ui(ui, |ui| {
        ui.style_mut().override_font_id = Some(egui::FontId::proportional(13.5));
        ui.visuals_mut().override_text_color = Some(KEY_TEXT);
        ui.menu_button("Datei", |ui| {
            ui.visuals_mut().override_text_color = None;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(13.5));
            if ui.add_enabled(idle, egui::Button::new("NC-Programm öffnen …   Strg+O")).clicked() {
                app.push(Action::OpenFileDialog);
            }
            ui.menu_button("Zuletzt geöffnet", |ui| {
                if app.config.recent_files.is_empty() {
                    ui.add_enabled(false, egui::Button::new("(keine)"));
                }
                for (index, path) in app.config.recent_files.clone().into_iter().enumerate() {
                    if ui.add_enabled(idle, egui::Button::new(format!("{}  {path}", (index + 1) % 10))).clicked() {
                        app.push(Action::LoadFile(path.into()));
                    }
                }
            });
            ui.separator();
            ui.separator();
            if ui.button("Beenden").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button("Ansicht", |ui| {
            ui.visuals_mut().override_text_color = None;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(13.5));
            for (text, delta) in
                [("Schrift größer   Strg++", 10), ("Schrift kleiner   Strg+-", -10), ("Schrift Standard   Strg+0", 0)]
            {
                if ui.button(text).clicked() {
                    app.push(Action::FontScale(delta));
                }
            }
        });
        ui.menu_button("Werkzeuge", |ui| {
            ui.visuals_mut().override_text_color = None;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(13.5));
            for (text, page) in [
                ("Loopback-Test …", Page::Diagnostics),
                ("Datenformat ermitteln (nur Mitlesen) …", Page::Diagnostics),
                ("Diagnosepaket exportieren …", Page::Diagnostics),
                ("Inbetriebnahme-Assistent …", Page::Commissioning),
                ("Mitschnitt (alles Empfangene in eine Datei) …", Page::Terminal),
                ("Werkzeuge / CamCraft …", Page::Tools),
                ("Grafik-Simulator (Programm am PC ansehen) …", Page::Simulator),
            ] {
                if ui.button(text).clicked() {
                    app.push(Action::Navigate(page));
                }
            }
        });
        ui.menu_button("Hilfe", |ui| {
            ui.visuals_mut().override_text_color = None;
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(13.5));
            for (text, doc) in [("Handbuch …", 0usize), ("Sicherheitskonzept …", 1), ("Inbetriebnahme …", 2)] {
                if ui.button(text).clicked() {
                    app.push(Action::HelpDoc(doc));
                    app.push(Action::Navigate(Page::Help));
                }
            }
        });
    });
}

fn header(app: &mut DeckelApp, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(bold("DECKEL FP2A", 20.0).color(Color32::WHITE));
            ui.label(RichText::new("DIALOG 11").size(13.0).color(HEADER_DIM).font(egui::FontId::proportional(13.0)));
        });
        ui.add_space(28.0);
        let info_width = (ui.available_width() - crate::theme::BANNER_WIDTH - 16.0).max(200.0);
        ui.allocate_ui_with_layout(Vec2::new(info_width, 54.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let (kind, text) = app.status.clone();
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(rect.center(), Vec2::splat(10.0)),
                    1.0,
                    status_color(kind),
                );
                ui.label(bold(text, 13.5).color(HEADER_TEXT));
            });
            let port = app.port_label();
            let mut link = app.profile.serial.summary();
            if app.profile.protocol.is_lsv2() {
                link.push_str(" | LSV2");
            }
            let proportional =
                |text: String, color: Color32| RichText::new(text).color(color).font(egui::FontId::proportional(12.5));
            ui.label(proportional(
                format!("{}  |  {link}", if port.is_empty() { "(kein Port)".to_string() } else { port }),
                HEADER_DIM,
            ));
            let verified = app.profile.verification_status == VerificationStatus::Verified;
            ui.label(proportional(
                format!(
                    "Profil: {}  ({})",
                    app.profile.display_name,
                    if verified { "verifiziert" } else { "NICHT verifiziert" }
                ),
                if verified { HEADER_DIM } else { Color32::from_rgb(0xff, 0xd8, 0x6b) },
            ));
        });
        ui.add_space(ui.available_width() - crate::theme::BANNER_WIDTH);
        connection_badge(app, ui);
    });
}

/// Interface in the header: the configured port, or a clear note when none is set.
fn connection_badge(app: &DeckelApp, ui: &mut Ui) {
    let port = app.port_label();
    let (fill, title, detail) = if port.trim().is_empty() {
        (ORANGE, "KEINE SCHNITTSTELLE".to_string(), "unter 8 Einstellungen wählen".to_string())
    } else {
        let detail = if app.standby.transfer {
            "● Empfang von der CNC läuft".to_string()
        } else if app.standby.active() {
            format!("{}  ● empfangsbereit", app.profile.serial.frame())
        } else {
            app.profile.serial.frame()
        };
        (Color32::from_rgb(0x2f, 0x6f, 0x3a), format!("SCHNITTSTELLE {port}"), detail)
    };
    egui::Frame::new().fill(fill).corner_radius(3.0).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(crate::theme::BANNER_WIDTH - 24.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(bold(&title, 14.0).color(Color32::WHITE));
            ui.label(RichText::new(detail).size(12.0).color(Color32::WHITE));
        });
    });
}

fn statusbar(app: &mut DeckelApp, ui: &mut Ui) {
    let text = |t: &str| RichText::new(t).color(KEY_TEXT).font(egui::FontId::proportional(12.5));
    ui.horizontal(|ui| {
        if let Some(task) = &app.task {
            ui.spinner();
            ui.label(text(&format!("{} läuft …  (Esc = Abbrechen)", task.kind.label())));
            ui.separator();
        }
        if let Some(message) = app.message.clone() {
            ui.label(text(&message));
            if ui.small_button(RichText::new("×").color(KEY_TEXT)).on_hover_text("Meldung ausblenden").clicked() {
                app.message = None;
            }
        }
        if let Some(error) = &app.log.file_error {
            ui.label(RichText::new(error).color(Color32::from_rgb(0x8a, 0x61, 0x00)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(text(&format!("DeckelLink {}", env!("CARGO_PKG_VERSION"))));
        });
    });
}

fn navigation(app: &mut DeckelApp, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for (index, page) in NAV_PAGES.iter().enumerate() {
        if nav_key(ui, index + 1, page.label(), app.page == *page).clicked() {
            app.push(Action::Navigate(*page));
        }
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new("HILFSFUNKTIONEN").size(11.0).color(HEADER_DIM).font(egui::FontId::proportional(11.0)));
    });
    for pair in AUX_PAGES.chunks(2) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let width = (ui.available_width() - 20.0) / 2.0;
            for (label, page) in pair {
                if hardware_key(ui, Vec2::new(width, 34.0), "", label, app.page == *page, true, None).clicked() {
                    app.push(Action::Navigate(*page));
                }
            }
        });
    }
}

/// The dark display: mode line, page content.
fn screen(app: &mut DeckelApp, ui: &mut Ui) {
    egui::Frame::new()
        .fill(SCREEN)
        .stroke(egui::Stroke::new(3.0, Color32::from_rgb(0x5f, 0x6b, 0x73)))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let number =
                NAV_PAGES.iter().position(|p| *p == app.page).map(|i| format!("{} ", i + 1)).unwrap_or_default();
            let sub = match app.page {
                Page::Transfer => app.send_state.label().to_string(),
                Page::Receive => app.receive_state.label().to_string(),
                Page::Help => crate::ui_extra::HELP_DOCUMENTS
                    .get(app.extra.help_doc)
                    .map(|(t, _)| (*t).to_string())
                    .unwrap_or_default(),
                _ => app.task.as_ref().map(|t| format!("{} läuft", t.kind.label())).unwrap_or_default(),
            };
            let path = if sub.is_empty() {
                format!("{number}{}", app.page.label().to_uppercase())
            } else {
                format!("{number}{}  ›  {}", app.page.label().to_uppercase(), sub.to_uppercase())
            };
            let right = format!("{}  {}", app.profile.serial.frame(), app.port_label());
            if app.page == Page::Simulator {
                crate::ui_sim::page(app, ui);
                return;
            }
            mode_line(ui, &path, &right);
            ui.add_space(8.0);
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // Full HD: content uses the screen width (1920 px window minus key column)
                ui.set_max_width(ui.available_width().min(1700.0));
                match app.page {
                    Page::Transfer => transfer_page(app, ui),
                    Page::Receive => receive_page(app, ui),
                    Page::Programs => programs_page(app, ui),
                    Page::Parameters => parameters_page(app, ui),
                    Page::Terminal => terminal_page(app, ui),
                    Page::Diagnostics => diagnostics_page(app, ui),
                    Page::Settings => settings_page(app, ui),
                    Page::Log => log_page(app, ui),
                    Page::Commissioning => crate::ui_extra::commissioning_page(app, ui),
                    Page::Help => crate::ui_extra::help_page(app, ui),
                    Page::Simulator => {}
                    Page::Tools => crate::ui_tools::page(app, ui),
                    Page::Extern => crate::ui_extern::page(app, ui),
                }
            });
        });
}

// ------------------------------------------------------------------ shared screen parts

pub fn error_panel(ui: &mut Ui, error: &UserFacingError) {
    message(ui, Tone::Error, &error.title, |ui| {
        if !error.causes.is_empty() {
            ui.label(RichText::new("Mögliche Ursachen:").color(DIM));
            for cause in &error.causes {
                ui.label(format!("- {cause}"));
            }
        }
        if !error.technical_details.is_empty() {
            egui::CollapsingHeader::new("Technische Details").id_salt(("error-details", &error.title)).show(ui, |ui| {
                ui.label(RichText::new(&error.technical_details).color(DIM));
            });
        }
    });
}

fn findings_list(ui: &mut Ui, findings: &[Finding]) {
    if findings.is_empty() {
        ui.label(RichText::new("KEINE AUFFÄLLIGKEITEN").color(GREEN));
        return;
    }
    for finding in findings {
        let tone = severity_tone(finding.severity);
        ui.horizontal_wrapped(|ui| {
            tag(ui, tone.tag(), tone.color());
            ui.label(&finding.message);
            let lines = finding.lines_text();
            if !lines.is_empty() {
                ui.label(RichText::new(format!("(Zeilen {lines})")).color(DIM));
            }
        });
    }
}

fn gate_hint(ui: &mut Ui, reasons: &[String]) {
    if !reasons.is_empty() && reasons.iter().all(|r| r == crate::logic::BUSY) {
        // the running transfer itself, not an error: say what is locked and how to end it
        ui.label(
            RichText::new("Vorgang läuft – weitere Aufträge erst nach dem Ende oder nach ABBRUCH (F8).").color(DIM),
        );
    } else if !reasons.is_empty() {
        ui.label(RichText::new(format!("GESPERRT: {}", reasons.join("; "))).color(ORANGE));
    }
}

pub(crate) fn progress_bar(ui: &mut Ui, percent: f64) {
    #[allow(clippy::cast_possible_truncation)]
    let fraction = (percent / 100.0) as f32;
    ui.add(
        egui::ProgressBar::new(fraction)
            .show_percentage()
            .fill(Color32::from_rgb(0x2b, 0x8a, 0x3e))
            .desired_height(20.0)
            .corner_radius(0.0),
    );
}

fn state_kind(state: SendState) -> StatusKind {
    match state {
        SendState::Completed | SendState::Ready => StatusKind::Ready,
        SendState::Failed => StatusKind::Error,
        SendState::Cancelled => StatusKind::Warning,
        SendState::Idle => StatusKind::Idle,
        _ => StatusKind::Active,
    }
}

// ------------------------------------------------------------------ pages

fn transfer_page(app: &mut DeckelApp, ui: &mut Ui) {
    if let Some(error) = app.send_error.clone() {
        error_panel(ui, &error);
    }
    let Some(program) = app.program.clone() else {
        screen_box(ui, "NC-Programm", |ui| {
            ui.label("Keine Datei geladen.");
            ui.label(
                RichText::new(
                    "F1 DATEI ÖFFNEN oder Datei auf das Fenster ziehen. Die Originaldatei wird nie verändert.",
                )
                .color(DIM),
            );
        });
        return;
    };
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        screen_box(left, "NC-Programm", |ui| {
            fields(
                ui,
                "file",
                &[
                    ("Datei", program.file_name()),
                    ("Pfad", program.path.display().to_string()),
                    ("Größe", format_bytes(program.original.len())),
                    ("Zeilen", program.analysis.line_count.to_string()),
                    ("Längste Zeile", format!("{} Zeichen", program.analysis.longest_line)),
                    (
                        "Programmende",
                        if program.analysis.has_program_end { "gefunden".into() } else { "NICHT gefunden".into() },
                    ),
                    ("SHA-256", program.analysis.sha256.get(..16).unwrap_or_default().to_string()),
                ],
            );
        });
        screen_box(right, "Prüfung", |ui| {
            findings_list(ui, &program.analysis.findings);
            if !program.firmware_hints.is_empty() {
                message(
                    ui,
                    Tone::Info,
                    "Hinweise aus der Firmware-Analyse (7.07, nicht an der Maschine geprüft)",
                    |ui| {
                        for hint in &program.firmware_hints {
                            ui.label(format!("- {hint}"));
                        }
                        ui.label(
                            RichText::new("Die Steuerung nimmt das vermutlich nicht an. Senden bleibt möglich.")
                                .color(DIM),
                        );
                    },
                );
            }
            if app.profile.transfer.append_program_end && !program.analysis.has_program_end {
                let mut append = app.append_end;
                if ui.checkbox(&mut append, "Fehlendes Programmende ergänzen (nur diese Übertragung)").changed() {
                    app.push(Action::SetAppendEnd(append));
                }
            }
            if let Some(err) = &program.transform_error {
                ui.label(RichText::new(format!("Aufbereitung: {err}")).color(RED));
            }
        });
    });
    screen_box(ui, "Übertragung", |ui| {
        lamp(ui, status_color(state_kind(app.send_state)), &app.send_state.label().to_uppercase());
        gate_hint(ui, &app.send_gate().reasons);
        if let Some(progress) = &app.send_progress {
            progress_bar(ui, progress.percent());
            ui.label(
                RichText::new(format!(
                    "{} von {}  |  Zeile {} von {}  |  {}",
                    format_bytes(progress.bytes_done),
                    format_bytes(progress.bytes_total),
                    progress.current_line,
                    progress.total_lines,
                    format_duration(progress.elapsed_s)
                ))
                .color(DIM),
            );
        }
    });
    crate::ui_run::run_box(app, ui);
    crate::ui_run::live_view(app, ui);
    if let Some(payload) = &program.payload {
        screen_box(
            ui,
            &format!("Transferdaten  {}  {} Zeilen", format_bytes(payload.data.len()), payload.line_count),
            |ui| {
                for note in &payload.applied {
                    ui.label(RichText::new(format!("- {note}")).color(DIM));
                }
                ScrollArea::vertical().max_height(260.0).id_salt("preview").show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (index, line) in preview_text(&payload.data, 400).lines().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{:>4}", index + 1)).color(DIM));
                            ui.label(RichText::new(line).color(TEXT));
                        });
                    }
                });
            },
        );
    }
}

fn receive_page(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Bedienung an der DIALOG 11 (an der FP2A beobachtet)", |ui| {
        fields(
            ui,
            "cnc-hint",
            &[
                ("Menü", "Hilfsbetriebsart DATEN-TRANSFER (3 8 7) → F2 Auslesen".into()),
                ("Gerät", "5 = RS232 4800 7E1 ohne Protokoll · 6 = DNC 9600 7E1 LSV2 (laut KONFIG I/O)".into()),
                ("Befehle", "vorbelegt ist % – Programmnummer dahinter, z. B. %10 für Programm 10".into()),
                ("Alles", "% löschen und !! eingeben – dann gibt die Steuerung alle Dateien aus".into()),
                ("Fehler", "nur % ohne Nummer → 5208: Syntaxfehler".into()),
            ],
        );
        ui.label(RichText::new("Erst hier F1 EMPFANGEN CNC → PC, dann an der CNC START drücken.").color(DIM));
        if app.profile.protocol.is_lsv2() {
            ui.label(
                RichText::new(
                    "Gerät 6 (DNC lokal): DeckelLink antwortet nach Handbuch 3 auf RDPP mit PTPP und fordert jeden \
                     Block mit T NB an. Mit F6 DNC-EMPFANG nimmt DeckelLink auch mehrere Programme (!!) nacheinander an.",
                )
                .color(DIM),
            );
        }
    });
    if app.dnc_active {
        message(ui, Tone::Info, "DNC-Empfang aktiv", |ui| {
            ui.label(format!(
                "DeckelLink wartet dauerhaft auf Übertragungen der CNC (LSV2, {}). Bisher empfangen: {}. Jede \
                 Übertragung wird als eigene Datei gespeichert; F6 beendet den DNC-Empfang.",
                app.profile.serial.frame(),
                app.dnc_count
            ));
            ui.label(
                RichText::new(
                    "Einlesen in die CNC und Nachladen: Datei auf der Seite „Senden PC → CNC“ laden und mit SENDEN bzw. NACHLADEN \
                     bestätigen – erst dann beantwortet DeckelLink eine Anforderung der CNC (TDPP).",
                )
                .color(DIM),
            );
        });
    }
    screen_box(ui, "Empfang", |ui| {
        ui.label("Ablauf: F1 EMPFANGEN CNC → PC, danach die Programmausgabe an der CNC auslösen.");
        ui.label(
            RichText::new("Empfangene Programme werden als neue Datei gespeichert - nie überschrieben.").color(DIM),
        );
        ui.add_space(4.0);
        lamp(ui, CYAN, &app.receive_state.label().to_uppercase());
        gate_hint(ui, &app.receive_gate().reasons);
        if let Some(progress) = &app.receive_progress {
            fields(
                ui,
                "receive-progress",
                &[
                    ("Empfangen", format_bytes(progress.bytes_received)),
                    ("Dauer", format_duration(progress.elapsed_s)),
                    ("Ohne Daten seit", format!("{:.1} s", progress.idle_s)),
                ],
            );
        }
    });
    if let Some(error) = app.receive_error.clone() {
        error_panel(ui, &error);
    }
    if let Some(summary) = app.receive_summary.clone() {
        let (tone, text) = if summary.complete {
            (Tone::Ok, "Programm vollständig empfangen".to_string())
        } else if summary.bytes == 0 {
            (Tone::Error, format!("Keine Daten empfangen ({})", summary.end_reason))
        } else {
            (Tone::Warn, "Programm möglicherweise UNVOLLSTÄNDIG - nicht ungeprüft verwenden".to_string())
        };
        message(ui, tone, &text, |ui| {
            fields(
                ui,
                "receive-result",
                &[
                    ("Zustand", summary.state.label().to_string()),
                    ("Ende", summary.end_reason.clone()),
                    ("Größe", format_bytes(summary.bytes)),
                    (
                        "Gespeichert",
                        summary.stored_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into()),
                    ),
                ],
            );
            for note in &summary.notes {
                ui.label(RichText::new(format!("- {note}")).color(DIM));
            }
            for finding in &summary.findings {
                ui.label(finding);
            }
        });
    }
}

fn programs_page(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, &format!("Empfangene Programme ({})", app.archive.len()), |ui| {
        ui.label(RichText::new(format!("Ordner: {}", app.paths.received.display())).color(DIM));
        ui.add_space(4.0);
        if app.archive.is_empty() {
            ui.label("Noch keine Programme empfangen.");
            return;
        }
        egui::Grid::new("archive").num_columns(5).spacing([18.0, 4.0]).striped(true).show(ui, |ui| {
            for title in ["DATEI", "STATUS", "GRÖSSE", "GEÄNDERT", ""] {
                ui.label(RichText::new(title).color(YELLOW));
            }
            ui.end_row();
            for entry in app.archive.clone() {
                ui.label(entry.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                match (entry.folder, entry.complete()) {
                    (_, Some(true)) => tag(ui, "VOLLSTÄNDIG", GREEN),
                    ("failed", _) | (_, Some(false)) => tag(ui, "UNVOLLSTÄNDIG", ORANGE),
                    _ => tag(ui, "OHNE METADATEN", DIM),
                };
                ui.label(format_bytes(usize::try_from(entry.size).unwrap_or(usize::MAX)));
                ui.label(entry.modified.map(|m| m.format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default());
                if ui.add_enabled(!app.busy(), screen_key("Zum Senden laden")).clicked() {
                    app.push(Action::LoadArchived(entry.path.clone()));
                }
                ui.end_row();
            }
        });
    });
}

fn diff_view(ui: &mut Ui, title: &str, diff: &ParameterDiff) {
    screen_box(ui, &format!("Vergleich {title}"), |ui| {
        ui.label(RichText::new(diff.summary()).color(YELLOW));
        if diff.diff_text.is_empty() {
            return;
        }
        ScrollArea::vertical().max_height(280.0).id_salt("diff").show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in diff.diff_text.lines() {
                let color = if line.starts_with('+') && !line.starts_with("+++") {
                    GREEN
                } else if line.starts_with('-') && !line.starts_with("---") {
                    RED
                } else {
                    DIM
                };
                ui.label(RichText::new(names::annotate(line)).color(color));
            }
        });
    });
}

/// Parameters of the chosen file (else of the backup) with their names, filterable; a value
/// can be changed here (creates an edited copy that becomes the file to write).
fn parameter_list(app: &mut DeckelApp, ui: &mut Ui) {
    let source = match (&app.param.candidate, app.param_backup()) {
        (Some(candidate), _) => Some(("Parameterdatei", decode_ascii(&candidate.data))),
        (None, Some(backup)) => Some(("Sicherung", decode_ascii(&backup.data))),
        (None, None) => None,
    };
    let Some((origin, text)) = source else { return };
    let filter = app.param.filter.trim().to_lowercase();
    let rows: Vec<(usize, String, String)> = text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let number = names::line_number(line)?;
            let name = names::parameter_name(number).map(|n| n.german).unwrap_or("–");
            let hit =
                filter.is_empty() || line.to_lowercase().contains(&filter) || name.to_lowercase().contains(&filter);
            hit.then(|| (index, line.trim_end().to_string(), name.to_string()))
        })
        .collect();
    let idle = !app.busy();
    screen_box(ui, &format!("Parameter der {origin} ({} angezeigt)", rows.len()), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Suche:").monospace().color(DIM));
            ui.add(
                egui::TextEdit::singleline(&mut app.param.filter)
                    .hint_text("Nummer oder Name, z. B. 01009 oder Vorschub")
                    .desired_width(320.0),
            );
        });
        ui.label(
            RichText::new(format!(
                "Namen aus der Firmware-Analyse (Software 7.07, {} Namen) – Zuordnung nicht an der Maschine bestätigt. \
                 „Ändern“ legt eine Kopie mit richtigen Prüfsummen an; geschrieben wird erst mit F3.",
                names::known_names()
            ))
            .color(DIM),
        );
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        let mut apply: Option<(usize, String)> = None;
        ScrollArea::vertical().max_height(320.0).id_salt("param-list").show_rows(
            ui,
            row_height,
            rows.len(),
            |ui, range| {
                ui.set_width(ui.available_width());
                for (index, line, name) in rows.get(range).unwrap_or_default() {
                    ui.horizontal(|ui| {
                        match &mut app.param.edit {
                            Some((editing, value)) if editing == index => {
                                let number = line.get(..6).unwrap_or_default();
                                ui.label(RichText::new(number).monospace().color(YELLOW));
                                let field = ui.add(egui::TextEdit::singleline(value).desired_width(130.0));
                                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if ui.small_button("Übernehmen").clicked() || enter {
                                    apply = Some((*index, value.clone()));
                                }
                                if ui.small_button("Abbrechen").clicked() {
                                    app.param.edit = None;
                                }
                            }
                            _ => {
                                ui.add_sized(
                                    [220.0, row_height],
                                    egui::Label::new(RichText::new(line).monospace().color(TEXT)).truncate(),
                                );
                                if ui.add_enabled(idle, egui::Button::new("Ändern").small()).clicked() {
                                    let value = line.get(7..).unwrap_or_default().trim().to_string();
                                    app.param.edit = Some((*index, value));
                                }
                            }
                        }
                        ui.label(RichText::new(name).color(CYAN));
                    });
                }
            },
        );
        if let Some((line, value)) = apply {
            app.param.edit = None;
            app.push(Action::ParamSetValue { line, value });
        }
    });
}

fn parameters_page(app: &mut DeckelApp, ui: &mut Ui) {
    ui.label(RichText::new(
        "Parameter nur als Datei, an der CNC unter KD7 „MP Transfer“ (Schlüsselschalter KD). Auslesen: erst hier F1, dann an der CNC Auslesen und Start. Schreiben: an der CNC Einlesen und Start, dann hier F3. Danach die Steuerung neu starten und zur Kontrolle erneut auslesen.",
    ).color(DIM));
    let param_profile = app.param_profile();
    ui.label(
        RichText::new(format!(
            "Profil für Parameter: {} ({}) – Parameter immer mit Handshake RTS/CTS, Profil änderbar unter 8 Einstellungen",
            param_profile.display_name,
            param_profile.serial.summary()
        ))
        .color(CYAN),
    );
    ui.add_space(6.0);
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        screen_box(left, "1  Sicherung (F1 Auslesen)", |ui| {
            if let Some((kind, text)) = app.param.status.clone() {
                lamp(ui, status_color(kind), &text);
            }
            if app.param.received_bytes > 0 && app.busy() {
                ui.label(format!("{} empfangen", format_bytes(app.param.received_bytes)));
            }
            let saved = app.param.backup.is_none();
            match app.param_backup().cloned() {
                Some(backup) => fields(
                    ui,
                    "backup",
                    &[
                        ("Datei", backup.path_name.clone()),
                        ("Größe", format_bytes(backup.data.len())),
                        ("SHA-256", backup.sha256().get(..16).unwrap_or_default().to_string()),
                        (
                            "Ausgelesen",
                            format!(
                                "{}{}",
                                backup.read_at.format("%d.%m.%Y %H:%M"),
                                if saved { " (gespeicherte Sicherung)" } else { "" }
                            ),
                        ),
                        ("Struktur", backup.structure().map(|s| s.summary()).unwrap_or_default()),
                        ("Prüfsummen", check_checksums(&backup.data).summary()),
                    ],
                ),
                None => {
                    ui.label(
                        RichText::new("Noch keine Sicherung – einmal PARAMETER AUSLESEN (danach an der CNC KD7: Auslesen, Start).")
                            .color(DIM),
                    );
                }
            }
            if let Some((ok, text)) = app.param.verify.clone() {
                message(ui, if ok { Tone::Ok } else { Tone::Error }, &text, |_| {});
            }
        });
        screen_box(right, "2  Parameterdatei (F2 Wählen)", |ui| match app.param.candidate.clone() {
            Some(candidate) => {
                fields(
                    ui,
                    "candidate",
                    &[
                        ("Datei", candidate.name.clone()),
                        ("Größe", format_bytes(candidate.data.len())),
                        ("SHA-256", candidate.analysis.sha256.get(..16).unwrap_or_default().to_string()),
                        ("Struktur", candidate.structure().map(|s| s.summary()).unwrap_or_default()),
                        ("Prüfsummen", check_checksums(&candidate.data).summary()),
                    ],
                );
                if !candidate.notes.is_empty() {
                    ui.label(
                        RichText::new(format!("Beim Schreiben ergänzt: {}", candidate.notes.join("; "))).color(CYAN),
                    );
                }
                findings_list(ui, &candidate.analysis.findings);
            }
            None => {
                ui.label(RichText::new("Keine Datei gewählt.").color(DIM));
            }
        });
    });
    if let Some(error) = app.param.error.clone() {
        error_panel(ui, &error);
    }
    screen_box(ui, "3  Schreiben (F3)", |ui| {
        let gate = app.parameter_gate();
        if gate.allowed {
            lamp(ui, GREEN, "BEREIT – F3 zeigt die Änderungen und schreibt nach einem Klick");
        }
        gate_hint(ui, &gate.reasons);
        for warning in &gate.warnings {
            ui.label(RichText::new(format!("Hinweis: {warning}")).color(YELLOW));
        }
        if let Some(progress) = &app.param.progress {
            progress_bar(ui, progress.percent());
        }
    });
    if let Some((title, diff)) = app.param.diff.clone() {
        diff_view(ui, &title, &diff);
    }
    parameter_list(app, ui);
    screen_box(ui, &format!("Gespeicherte Parametersätze ({})", app.param.sets.len()), |ui| {
        egui::Grid::new("param-sets").num_columns(4).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
            for set in app.param.sets.clone() {
                ui.label(set.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                if set.complete() {
                    tag(ui, "VOLLSTÄNDIG", GREEN);
                } else {
                    tag(ui, "UNVOLLSTÄNDIG", ORANGE);
                }
                if ui.add(screen_key("Vergleichen")).clicked() {
                    app.push(Action::ParamCompare(set.path.clone()));
                }
                if ui.add_enabled(!app.busy(), screen_key("Zum Schreiben wählen")).clicked() {
                    app.push(Action::ParamSelectFile(set.path.clone()));
                }
                ui.end_row();
            }
        });
    });
}

fn terminal_page(app: &mut DeckelApp, ui: &mut Ui) {
    let capturing = app.task.as_ref().is_some_and(|t| t.kind == crate::worker::TaskKind::Capture);
    debug_box(app, ui, capturing);
    ui.label(RichText::new(format!(
        "{} Einträge (max. {})  |  Anzeige {}  |  Rohdaten gelangen nur bei aktiviertem Rohdatenprotokoll in die Protokolldatei.",
        app.traffic.len(),
        app.config.terminal_history_lines,
        if app.terminal_hex { "HEX" } else { "ASCII" }
    )).color(DIM));
    ui.add_space(4.0);
    screen_box(ui, "Datenverkehr", |ui| {
        ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).id_salt("terminal").show(ui, |ui| {
            ui.set_width(ui.available_width());
            if app.traffic.is_empty() {
                ui.label(RichText::new("Noch keine Daten.").color(DIM));
            }
            for event in &app.traffic {
                let (dir, color) = match event.direction {
                    Direction::Tx => ("TX", CYAN),
                    Direction::Rx => ("RX", GREEN),
                };
                let text = if app.terminal_hex { hex_line(&event.data) } else { ascii_line(&event.data) };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(event.timestamp.format("%H:%M:%S%.3f").to_string()).color(DIM));
                    ui.label(mono_bold(dir, 13.5).color(color));
                    ui.label(RichText::new(text).color(TEXT));
                });
            }
        });
    });
}

/// Guided debug recordings: choose the test, follow the steps at the CNC, send the files.
fn debug_box(app: &mut DeckelApp, ui: &mut Ui, capturing: bool) {
    use crate::debug_tests::{get, DEBUG_TESTS};
    let test = get(app.debug_test);
    screen_box(ui, "Debug-Mitschnitt – für die Auswertung", |ui| {
        let mut selected = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Test:").monospace().color(DIM));
            ui.add_enabled_ui(!app.busy(), |ui| {
                egui::ComboBox::from_id_salt("debug-test").width(520.0).selected_text(test.title).show_ui(ui, |ui| {
                    for (index, entry) in DEBUG_TESTS.iter().enumerate() {
                        if ui.selectable_label(index == app.debug_test, entry.title).clicked() {
                            selected = Some(index);
                        }
                    }
                });
            });
        });
        if let Some(index) = selected {
            app.push(Action::SelectDebugTest(index));
        }
        ui.label(RichText::new(test.purpose).color(TEXT));
        ui.label(
            RichText::new(format!(
                "Modus: {}  |  Profil: {} ({})",
                test.mode.label(),
                app.profile.display_name,
                app.profile.serial.frame()
            ))
            .monospace()
            .color(DIM),
        );
        if test.needs_lsv2() && !app.profile.protocol.is_lsv2() {
            message(ui, Tone::Warn, "LSV2-Profil nötig", |ui| {
                ui.label("Unter 8 Einstellungen das Profil „DIALOG 11 – DNC/LSV2 9600 7E1 (Gerät 6)“ wählen.");
            });
        }
        for (i, step) in test.steps.iter().enumerate() {
            ui.label(RichText::new(format!("{}. {step}", i + 1)).color(TEXT));
        }
        ui.label(
            RichText::new(
                "DeckelLink sendet in keinem Test Programme, Befehle oder Anforderungen – höchstens LSV2-Quittungen. \
                 Es entstehen drei Dateien im Ordner raw: .bin (Rohdaten), .log.txt (Zeitablauf mit Steuerzeichen, \
                 Telegrammen und Leitungszuständen) und .hex.txt. Diese Dateien zur Auswertung schicken; F4 öffnet \
                 den Ordner.",
            )
            .size(11.5)
            .color(DIM),
        );
        if let Some(path) = &app.capture_file {
            let bytes: usize = if capturing {
                app.traffic.iter().filter(|t| t.direction == Direction::Rx).map(|t| t.data.len()).sum()
            } else {
                std::fs::metadata(path).map_or(0, |m| usize::try_from(m.len()).unwrap_or(0))
            };
            let (tone, title) =
                if capturing { (Tone::Info, "Mitschnitt läuft") } else { (Tone::Ok, "Letzter Mitschnitt") };
            message(ui, tone, title, |ui| {
                ui.label(RichText::new(format!("{}  –  {}", path.display(), format_bytes(bytes))).monospace());
                if !capturing {
                    for line in &app.debug_summary {
                        ui.label(line);
                    }
                }
            });
        }
    });
}

fn line_state(ui: &mut Ui, name: &str, value: Option<bool>) {
    match value {
        Some(true) => tag(ui, &format!("{name} EIN"), GREEN),
        Some(false) => tag(ui, &format!("{name} AUS"), DIM),
        None => tag(ui, &format!("{name} ?"), DIM),
    };
}

fn diagnostics_page(app: &mut DeckelApp, ui: &mut Ui) {
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        screen_box(left, "Serielle Anschlüsse (F1)", |ui| {
            if app.ports.is_empty() {
                ui.label(RichText::new("Keine gefunden (oder noch nicht gesucht).").color(DIM));
            }
            for port in &app.ports {
                ui.label(port.label());
            }
        });
        screen_box(right, "Modemleitungen", |ui| match app.modem {
            Some(m) => {
                ui.horizontal_wrapped(|ui| {
                    line_state(ui, "CTS", m.cts);
                    line_state(ui, "DSR", m.dsr);
                    line_state(ui, "DCD", m.dcd);
                    line_state(ui, "RI", m.ri);
                    line_state(ui, "RTS", m.rts);
                    line_state(ui, "DTR", m.dtr);
                });
            }
            None => {
                ui.label(RichText::new("Werte erscheinen während einer Übertragung.").color(DIM));
            }
        });
    });
    crate::ui_extra::diagnostics_tools(app, ui);
    screen_box(ui, "Programm und Profil", |ui| {
        fields(
            ui,
            "program-info",
            &[
                ("Version", format!("DeckelLink {} (Rust)", env!("CARGO_PKG_VERSION"))),
                ("Profil", format!("{} ({})", app.profile.display_name, app.profile.id)),
                ("Status", app.profile.verification_status.label().to_string()),
                ("Datenordner", app.paths.root.display().to_string()),
                ("Protokolle", app.paths.logs.display().to_string()),
            ],
        );
        for warning in safety_warnings(&app.profile) {
            message(ui, Tone::Warn, &warning, |_| {});
        }
        for problem in app.store.problems.clone() {
            message(ui, Tone::Error, &format!("Profilproblem: {problem}"), |_| {});
        }
    });
}

fn settings_page(app: &mut DeckelApp, ui: &mut Ui) {
    screen_box(ui, "Schnittstelle zur Maschine", |ui| {
        ui.add_enabled_ui(!app.busy(), |ui| {
            let mut changed = false;
            egui::Grid::new("connection").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                ui.label("Verbindungsart:");
                egui::ComboBox::from_id_salt("conn-kind")
                    .selected_text(app.config.connection_kind.label())
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        for kind in ConnectionKind::ALL {
                            changed |=
                                ui.selectable_value(&mut app.config.connection_kind, kind, kind.label()).changed();
                        }
                    });
                ui.end_row();
                match app.config.connection_kind {
                    ConnectionKind::Serial => {
                        ui.label("COM-Port:");
                        ui.horizontal(|ui| {
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut app.config.port)
                                        .desired_width(140.0)
                                        .hint_text("z. B. COM3"),
                                )
                                .lost_focus();
                            egui::ComboBox::from_id_salt("ports").selected_text("Auswahl").show_ui(ui, |ui| {
                                for port in app.ports.clone() {
                                    if ui.selectable_label(app.config.port == port.device, port.label()).clicked() {
                                        app.config.port = port.device.clone();
                                        changed = true;
                                    }
                                }
                            });
                            if ui.add(screen_key("Suchen")).clicked() {
                                app.push(Action::RefreshPorts);
                            }
                        });
                        ui.end_row();
                    }
                    ConnectionKind::Tcp | ConnectionKind::Rfc2217 => {
                        ui.label("Adapter (IP/Name):");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut app.config.network_host).desired_width(220.0))
                            .lost_focus();
                        ui.end_row();
                        ui.label("TCP-Port:");
                        changed |=
                            ui.add(egui::DragValue::new(&mut app.config.network_port).range(1..=65535)).changed();
                        ui.end_row();
                    }
                }
            });
            if changed {
                app.push(Action::SaveConfig);
            }
        });
    });
    screen_box(ui, "Profil Maschinenparameter", |ui| {
        ui.add_enabled_ui(!app.busy(), |ui| {
            let current = app.config.parameter_profile_id.clone();
            let label =
                if current.is_empty() { "wie Normalbetrieb".to_string() } else { app.param_profile().display_name };
            egui::ComboBox::from_id_salt("param-profile").selected_text(label).width(480.0).show_ui(ui, |ui| {
                if ui.selectable_label(current.is_empty(), "wie Normalbetrieb").clicked() {
                    app.push(Action::SelectParamProfile(String::new()));
                }
                for profile in app.store.profiles().to_vec() {
                    if ui.selectable_label(profile.id == current, &profile.display_name).clicked() {
                        app.push(Action::SelectParamProfile(profile.id.clone()));
                    }
                }
            });
        });
        ui.add_enabled_ui(!app.busy(), |ui| {
            ui.horizontal(|ui| {
                ui.label("Baudrate für Parameter:");
                let current = app.config.parameter_baud;
                let base = app.param_profile_selected().serial.baud_rate;
                let label = |b: u32| if b == 0 { format!("wie Profil ({base})") } else { b.to_string() };
                let mut chosen = current;
                egui::ComboBox::from_id_salt("param-baud").selected_text(label(current)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, 0, label(0));
                    for baud in deckellink_core::parameters::PARAMETER_BAUD_RATES {
                        ui.selectable_value(&mut chosen, baud, baud.to_string());
                    }
                });
                if chosen != current {
                    app.config.parameter_baud = chosen;
                    app.push(Action::SaveConfig);
                }
            });
        });
        ui.label(
            RichText::new(
                "Handshake für Parameter: immer RTS/CTS (fest, nicht änderbar). Die Baudrate muss zu KD76 \
                 „Konfig I/O“ an der Steuerung passen (KD7 MP Transfer: Kanal 1, Gerät 1).",
            )
            .color(CYAN),
        );
        ui.label(
            RichText::new(
                "Für Parameter auslesen und schreiben, z. B. Gerät 5 (RS232 4800 7E1), während Programme über \
                 Gerät 6 (DNC) laufen. Gleiche Schnittstelle, eigene Übertragungseinstellungen.",
            )
            .color(DIM),
        );
    });
    screen_box(ui, "Profil Normalbetrieb – Programme senden und empfangen (F3 Bearbeiten  F4 Kopieren  F5 Löschen  F6 Export  F7 Import)", |ui| {
        ui.add_enabled_ui(!app.busy(), |ui| {
            egui::ComboBox::from_id_salt("profile")
                .selected_text(app.profile.display_name.clone())
                .width(480.0)
                .show_ui(ui, |ui| {
                    for profile in app.store.profiles().to_vec() {
                        if ui.selectable_label(profile.id == app.profile.id, &profile.display_name).clicked() {
                            app.push(Action::SelectProfile(profile.id.clone()));
                        }
                    }
                });
        });
        let p = app.profile.clone();
        fields(
            ui,
            "profile-info",
            &[
                ("Schnittstelle", p.serial.summary()),
                ("Protokoll", p.protocol.mode.label().to_string()),
                ("Zeilenende", p.transfer.line_ending.as_str().to_uppercase()),
                ("Programmende", p.transfer.program_end.clone()),
                ("Status", p.verification_status.label().to_string()),
            ],
        );
        if !p.description.is_empty() {
            ui.label(RichText::new(&p.description).color(DIM));
        }
        crate::ui_extra::profile_editor(app, ui);
    });
    screen_box(ui, "Anzeige und Protokoll", |ui| {
        let mut changed = false;
        egui::Grid::new("display").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            ui.label("Schriftgröße (%):");
            changed |= ui.add(egui::DragValue::new(&mut app.config.font_scale_percent).range(80..=200)).changed();
            ui.end_row();
            ui.label("Protokollstufe:");
            egui::ComboBox::from_id_salt("loglevel").selected_text(app.config.log_level.clone()).show_ui(ui, |ui| {
                for level in deckellink_core::appdata::LOG_LEVELS {
                    changed |= ui.selectable_value(&mut app.config.log_level, level.to_string(), level).changed();
                }
            });
            ui.end_row();
        });
        changed |= ui
            .checkbox(&mut app.config.show_safety_notice, "Sicherheitshinweis vor realen Übertragungen anzeigen")
            .changed();
        ui.horizontal(|ui| {
            ui.label("Netzwerkordner:");
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut app.config.network_dir)
                        .desired_width(360.0)
                        .hint_text("z. B. \\\\server\\cnc oder N:\\CNC"),
                )
                .lost_focus();
            if ui.button("Ordner …").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.config.network_dir = dir.display().to_string();
                    changed = true;
                }
            }
        });
        if changed {
            // the network tab follows the setting
            app.ext.net.dir = None;
            app.ext.net.files.clear();
        }
        ui.label(
            RichText::new(
                "DeckelLink arbeitet lokal. Der Netzwerkordner erscheint auf der Seite „CNC-Dateien“ rechts als Reiter \
                 „Netzwerk“; Dateien werden nur auf Knopfdruck hin- und herkopiert, nie überschrieben.",
            )
            .color(DIM),
        );
        changed |= ui
            .checkbox(
                &mut app.config.auto_receive,
                "Automatisch empfangen: DeckelLink wartet im Hintergrund auf Ausgaben der CNC (DNC lokal, \
                 Parameterausgabe) und meldet Start, Ende und Abbruch",
            )
            .changed();
        ui.label(
            RichText::new(
                "Nur Empfangen läuft automatisch. Will die CNC einlesen oder nachladen, lädt DeckelLink die passende \
                 Datei und zeigt 20 s lang die Bestätigung – gesendet wird erst nach dem Klick, sonst antwortet \
                 DeckelLink „nicht bereit“. Die Schnittstelle ist dabei durch DeckelLink belegt.",
            )
            .color(DIM),
        );
        changed |= ui
            .checkbox(
                &mut app.config.raw_traffic_logging,
                "Rohdatenprotokoll in die Protokolldatei schreiben (enthält NC-Daten)",
            )
            .changed();
        if changed {
            app.push(Action::SaveConfig);
        }
        ui.label(RichText::new(format!("Datenordner: {}", app.paths.root.display())).color(DIM));
    });
}

fn log_page(app: &mut DeckelApp, ui: &mut Ui) {
    ui.label(
        RichText::new(format!("Anzeige ab {}  |  Es werden keine NC-Inhalte protokolliert.", app.log_filter.as_str()))
            .color(DIM),
    );
    ui.add_space(4.0);
    screen_box(ui, "Ereignisse", |ui| {
        ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).id_salt("log").show(ui, |ui| {
            for entry in app.log.entries.iter().filter(|e| e.level >= app.log_filter) {
                let color = match entry.level {
                    Level::Error => RED,
                    Level::Warning => ORANGE,
                    Level::Debug => DIM,
                    Level::Info => TEXT,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&entry.time).color(DIM));
                    ui.label(RichText::new(format!("{:<7}", entry.level.as_str())).color(color));
                    ui.label(RichText::new(&entry.message).color(color));
                });
            }
        });
    });
}

// ------------------------------------------------------------------ dialogs

fn dialogs(app: &mut DeckelApp, ctx: &egui::Context) {
    let Some(dialog) = app.dialog.clone() else { return };
    let modal = egui::Modal::new(egui::Id::unique("deckellink-dialog")).show(ctx, |ui| {
        ui.set_max_width(680.0);
        match dialog {
            Dialog::ConfirmSend { drip_feed, suppress } => confirm_send(app, ui, drip_feed, suppress),
            Dialog::ParamWrite => param_write(app, ui),
            Dialog::DeleteProfile => crate::ui_extra::delete_profile_dialog(app, ui),
            Dialog::MarkVerified => crate::ui_extra::mark_verified_dialog(app, ui),
            Dialog::RunFinished { title, lines } => run_finished_dialog(app, ui, &title, &lines),
        }
    });
    if modal.should_close() {
        app.push(Action::CloseDialog);
    }
}

fn run_finished_dialog(app: &mut DeckelApp, ui: &mut Ui, title: &str, lines: &[String]) {
    dialog_title(ui, title);
    for line in lines {
        ui.label(RichText::new(line).size(15.0));
    }
    let (cancel, confirm) = dialog_keys(ui, "SCHLIESSEN", "OK", true, None);
    if cancel || confirm {
        app.push(Action::CloseDialog);
    }
}

/// Dialog title as a mode line.
pub fn dialog_title(ui: &mut Ui, title: &str) {
    mode_line(ui, &title.to_uppercase(), "");
    ui.add_space(8.0);
}

/// Dialog keys: cancel key left, confirming key right (style of the softkeys).
pub fn dialog_keys(
    ui: &mut Ui,
    cancel: &str,
    confirm: &str,
    enabled: bool,
    fill: Option<(Color32, Color32)>,
) -> (bool, bool) {
    ui.add_space(10.0);
    let mut result = (false, false);
    ui.horizontal(|ui| {
        result.0 = hardware_key(ui, Vec2::new(170.0, 42.0), "", cancel, false, true, None).clicked();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            result.1 = hardware_key(ui, Vec2::new(230.0, 42.0), "", confirm, false, enabled, fill).clicked();
        });
    });
    result
}

fn mode_fill(simulation: bool) -> Option<(Color32, Color32)> {
    Some(if simulation { (SIM_FILL, SIM_TEXT) } else { (REAL_FILL, REAL_TEXT) })
}

fn confirm_send(app: &mut DeckelApp, ui: &mut Ui, drip_feed: bool, mut suppress: bool) {
    dialog_title(ui, if drip_feed { "Nachladebetrieb bestätigen" } else { "Übertragung bestätigen" });
    let simulation = app.simulation();
    mode_banner(ui, simulation, &app.port_label());
    ui.add_space(8.0);
    let Some(program) = app.program.clone() else {
        app.push(Action::CloseDialog);
        return;
    };
    let Some(payload) = program.payload.clone() else {
        app.push(Action::CloseDialog);
        return;
    };
    let held = app.standby.held.clone();
    if let Some(held) = &held {
        message(ui, Tone::Error, &format!("CNC fordert %{} an und wartet", held.name), |ui| {
            ui.label(
                RichText::new(format!("Noch {} s – danach antwortet DeckelLink „nicht bereit“.", held.remaining_s()))
                    .strong()
                    .size(16.0),
            );
            ui.label(
                "Nach der Bestätigung sendet DeckelLink sofort. Einlesen oder Nachladebetrieb wählt die CNC; hier nur \
                 angeben, was an der CNC gestartet wurde (Nachladebetrieb wartet länger auf „Speicher frei“).",
            );
            let mut drip = drip_feed;
            ui.horizontal(|ui| {
                ui.radio_value(&mut drip, false, "Einlesen");
                ui.radio_value(&mut drip, true, "Nachladebetrieb");
            });
            if drip != drip_feed {
                app.dialog = Some(Dialog::ConfirmSend { drip_feed: drip, suppress });
            }
        });
    }
    let verified = app.profile.verification_status == VerificationStatus::Verified;
    fields(
        ui,
        "confirm",
        &[
            ("Datei", program.file_name()),
            ("Transferdaten", format!("{} Bytes, {} Zeilen", payload.data.len(), payload.line_count)),
            (
                "Profil",
                format!(
                    "{} ({})",
                    app.profile.display_name,
                    if verified { "verifiziert" } else { "NICHT verifiziert" }
                ),
            ),
            ("Schnittstelle", format!("{} | {}", app.port_label(), app.profile.serial.summary())),
            ("Protokoll", app.profile.protocol.mode.label().to_string()),
        ],
    );
    for note in &payload.applied {
        ui.label(RichText::new(format!("Aufbereitung: {note}")).color(DIM));
    }
    if app.profile.protocol.is_lsv2() {
        // what DeckelLink completes on the copy it sends (checksums, program number)
        let ident = held.as_ref().map(|h| String::from_utf8_lossy(h.request.get(4..).unwrap_or_default()).into_owned());
        let adapted =
            deckellink_core::transfer::dnc_transfer::adapt_program_name(ident.as_deref().unwrap_or(""), &payload.data);
        match adapted {
            Ok((_, notes)) if !notes.is_empty() => {
                let warn = notes.iter().any(|n| n.contains("passten nicht"));
                let tone = if warn { Tone::Warn } else { Tone::Info };
                message(ui, tone, "Wird beim Senden ergänzt (Kopie, Originaldatei bleibt unverändert)", |ui| {
                    for note in &notes {
                        ui.label(format!("- {note}"));
                    }
                });
            }
            Ok(_) => {}
            Err(reason) => message(ui, Tone::Error, "Nicht sendbar", |ui| {
                ui.label(reason);
            }),
        }
    }
    if payload.appended_program_end {
        message(ui, Tone::Warn, "Programmende wird auf Ihre Bestätigung hin ergänzt.", |_| {});
    }
    let notes = app.library_send_notes(&program.path);
    if !notes.is_empty() {
        message(ui, Tone::Error, "Werkzeugdatei", |ui| {
            for note in &notes {
                ui.label(note.as_str());
            }
        });
    }
    let warnings: Vec<String> = program.analysis.warnings().map(|w| w.message.clone()).collect();
    if !warnings.is_empty() {
        // shown here; starting the transfer counts as having seen them
        message(ui, Tone::Warn, "Warnungen", |ui| {
            for warning in &warnings {
                ui.label(format!("- {warning}"));
            }
        });
    }
    ui.label(RichText::new(SCOPE_NOTICE).color(DIM));
    if app.profile.protocol.is_lsv2() {
        message(ui, Tone::Info, "DNC lokal (Handbuch 3)", |ui| {
            ui.label(if held.is_some() {
                "Die Anforderung der CNC (TDPP) liegt bereits vor: DeckelLink antwortet nach der Bestätigung mit \
                 PRPP und liefert die Daten nur, wenn die CNC sie mit T NB anfordert."
            } else if drip_feed {
                "Nach der Bestätigung wartet DeckelLink auf die Anforderung der CNC (TDPP). An der CNC das \
                 Programm im Nachladebetrieb (Gerät 6) wählen und dort starten. DeckelLink liefert die Daten \
                 nur, wenn die CNC sie mit T NB anfordert."
            } else {
                "Nach der Bestätigung wartet DeckelLink auf die Anforderung der CNC (TDPP). An der CNC: \
                 DATEN-TRANSFER → Einlesen, Gerät 6, freie Programmnummer (z. B. %99), START. Die Datei wird \
                 genau einmal übertragen."
            });
            ui.label(
                "Programmnummer: Fordert die CNC eine andere Nummer an als im Dateikopf steht (z. B. %99 statt \
                 %10), passt DeckelLink die Kopfzeilen beim Senden an. Prüfsummen: DeckelLink berechnet sie \
                 beim Senden selbst und ergänzt fehlende „?“-Zeilen. Die Originaldatei bleibt unverändert.",
            );
        });
    }
    ui.add_space(4.0);
    if drip_feed {
        message(ui, Tone::Error, "Nachladebetrieb", |ui| {
            ui.label(DRIP_FEED_NOTICE);
        });
    }
    let show_notice = app.config.show_safety_notice && !simulation;
    if show_notice {
        message(ui, Tone::Warn, "Sicherheitshinweis", |ui| {
            ui.label(SAFETY_NOTICE);
            if ui.checkbox(&mut suppress, "Sicherheitshinweis künftig nicht mehr anzeigen").changed() {
                app.dialog = Some(Dialog::ConfirmSend { drip_feed, suppress });
            }
        });
    }
    let label = if drip_feed {
        "NACHLADEBETRIEB STARTEN"
    } else if simulation {
        "SIMULATION STARTEN"
    } else {
        "ÜBERTRAGUNG STARTEN"
    };
    let (cancelled, confirmed) = dialog_keys(ui, "ABBRUCH", label, true, mode_fill(simulation));
    if cancelled {
        app.push(Action::CloseConfirm);
    }
    if confirmed {
        app.push(Action::ConfirmSend { suppress_safety_notice: show_notice && suppress });
    }
}

fn param_write(app: &mut DeckelApp, ui: &mut Ui) {
    dialog_title(ui, "Maschinenparameter schreiben");
    mode_banner(ui, app.simulation(), &app.port_label());
    ui.add_space(8.0);
    let gate = app.parameter_gate();
    if let Some(candidate) = &app.param.candidate {
        let compared = app.param_backup().map_or_else(
            || "– (keine Sicherung)".to_string(),
            |b| format!("{} ({})", b.path_name, b.read_at.format("%d.%m.%Y %H:%M")),
        );
        let groups = candidate.structure().map(|s| s.summary()).unwrap_or_default();
        fields(
            ui,
            "param-write",
            &[
                ("Datei", format!("{} ({})", candidate.name, format_bytes(candidate.data.len()))),
                ("Inhalt", groups),
                ("Verglichen mit", compared),
                ("Änderungen", gate.diff.as_ref().map(ParameterDiff::summary).unwrap_or_else(|| "–".into())),
            ],
        );
        if !candidate.notes.is_empty() {
            let tone = if candidate.mismatched > 0 { Tone::Warn } else { Tone::Info };
            message(ui, tone, "Wird beim Schreiben ergänzt (Kopie, Originaldatei bleibt unverändert)", |ui| {
                for note in &candidate.notes {
                    ui.label(note);
                }
                if candidate.mismatched > 0 {
                    ui.label(
                        RichText::new(
                            "Prüfsummen passten nicht zum Inhalt: Datei wurde von Hand geändert oder ist beschädigt.",
                        )
                        .color(ORANGE),
                    );
                }
            });
        }
    }
    if let Some(diff) = &gate.diff {
        ScrollArea::vertical().max_height(220.0).id_salt("param-write-diff").show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in diff.diff_text.lines().filter(|l| {
                (l.starts_with('+') || l.starts_with('-')) && !l.starts_with("+++") && !l.starts_with("---")
            }) {
                let color = if line.starts_with('+') { GREEN } else { RED };
                ui.label(RichText::new(names::annotate(line)).monospace().color(color));
            }
        });
    }
    for warning in &gate.warnings {
        ui.label(RichText::new(format!("Hinweis: {warning}")).color(ORANGE));
    }
    ui.label(RichText::new(PARAMETER_WRITE_NOTICE).color(DIM));
    ui.label("An der CNC: Schlüsselschalter KD, KD7 „MP Transfer“, Gruppen wählen, Einlesen und Start drücken – dann hier PARAMETER SCHREIBEN. Wenn die gelbe Markierung weg ist: Steuerung neu starten, dann zur Kontrolle auslesen.");
    let (cancelled, confirmed) =
        dialog_keys(ui, "ABBRUCH", "PARAMETER SCHREIBEN", gate.allowed, mode_fill(app.simulation()));
    if cancelled {
        app.push(Action::CloseDialog);
    }
    if confirmed {
        app.push(Action::ParamConfirmWrite);
    }
}
