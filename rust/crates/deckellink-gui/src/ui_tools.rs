//! Page "Werkzeuge": tool list, tool form, 3D view with data, and the SK40 holder table.

use egui::{RichText, ScrollArea, Ui, Vec2};

use deckellink_core::sim::py_g;
use deckellink_core::tooldb::Tool;
use deckellink_core::toolmodel::{
    computed_length, holder_profile, tool_profile, Holder, HolderKind, ToolKind, SK40_GAUGE_D,
};

use crate::app::{Action, DeckelApp};
use crate::lib_app::LibAction;
use crate::theme::{fields, message, screen_box, Tone, DIM, GREEN, ORANGE, RED, TEXT, YELLOW};
use crate::tool_app::{cutting_speed, feed_per_tooth, geometry, tool_hints, ToolAction, ToolsView};
use crate::ui_tool3d::{self, Body, DiameterMark, Dimension};
use deckellink_core::toolusage::{LifeState, ToolUsage};

const PANEL_HEIGHT: f32 = 640.0;
const LIST_WIDTH: f32 = 330.0;
const FORM_WIDTH: f32 = 440.0;

fn mm(value: f64) -> String {
    format!("{} mm", py_g((value * 1000.0).round() / 1000.0)).replace('.', ",")
}

fn number(value: f64, unit: &str) -> String {
    if value > 0.0 {
        format!("{} {unit}", py_g(value)).replace('.', ",")
    } else {
        "-".into()
    }
}

pub fn page(app: &mut DeckelApp, ui: &mut Ui) {
    let mut action = None;
    ui.horizontal(|ui| {
        for (view, label, count, dirty) in [
            (ToolsView::Tools, "Werkzeuge", app.lib.tools.len(), app.tools_dirty()),
            (ToolsView::Holders, "SK40-Halter", app.lib.holders.len(), app.holders_dirty()),
            (ToolsView::Cutting, "Schnittdaten", app.lib.cutting_rows.len(), app.cutting_dirty()),
            (ToolsView::CamCraft, "CamCraft", app.lib.cam.preview.as_ref().map_or(0, |p| p.rows.len()), false),
        ] {
            let mark = if dirty { " *" } else { "" };
            let caption =
                if view == ToolsView::CamCraft { label.to_string() } else { format!("{label} ({count}){mark}") };
            let text = RichText::new(caption).monospace().size(15.0);
            if ui.selectable_label(app.lib.tools_view == view, text).clicked() {
                action = Some(ToolAction::View(view));
            }
        }
        if app.tools_dirty() || app.holders_dirty() || app.cutting_dirty() {
            ui.label(RichText::new("* nicht gespeicherte Änderungen (F4 speichern)").color(ORANGE));
        }
    });
    if let Some(action) = action {
        app.push(Action::Lib(LibAction::Tool(action)));
    }
    ui.add_space(4.0);
    match app.lib.tools_view {
        ToolsView::Tools => {
            tools_view(app, ui);
            ui.add_space(6.0);
            crate::ui_lib::tool_template(app, ui);
        }
        ToolsView::Holders => holders_view(app, ui),
        ToolsView::Cutting => cutting_view(app, ui),
        ToolsView::CamCraft => crate::ui_cam::page(app, ui),
    }
}

type Column = fn(&mut DeckelApp, &mut Ui) -> Option<ToolAction>;

/// Three columns of fixed height: list, form, 3D view with data. Returns the actions.
fn columns(app: &mut DeckelApp, ui: &mut Ui, list: Column, form: Column, display: fn(&mut DeckelApp, &mut Ui)) {
    let column = egui::Layout::top_down(egui::Align::Min);
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(LIST_WIDTH, PANEL_HEIGHT), column, |ui| {
            ui.set_width(LIST_WIDTH);
            actions.extend(list(app, ui));
        });
        ui.allocate_ui_with_layout(Vec2::new(FORM_WIDTH, PANEL_HEIGHT), column, |ui| {
            ui.set_width(FORM_WIDTH);
            actions.extend(form(app, ui));
        });
        let rest = (ui.available_width() - 4.0).max(280.0);
        ui.allocate_ui_with_layout(Vec2::new(rest, PANEL_HEIGHT), column, |ui| {
            ui.set_width(rest);
            display(app, ui);
        });
    });
    for action in actions {
        app.push(Action::Lib(LibAction::Tool(action)));
    }
}

pub(crate) fn tool_bodies(tool: &Tool, holder: Option<&Holder>) -> (Vec<Body>, Vec<Dimension>, Vec<DiameterMark>) {
    let kind = ToolKind::from_text(&tool.kind);
    let offset = holder.map_or(0.0, |h| h.gauge_length);
    let flutes = u32::try_from(tool.flutes.clamp(0, 12)).unwrap_or(0);
    let mut bodies = Vec::new();
    if let Some(h) = holder {
        bodies.push(Body::holder(holder_profile(h)));
    }
    let style = ui_tool3d::CutterStyle::for_tool(kind, flutes, tool.diameter, offset, tool.stick_out, tool.cut_length);
    bodies.push(Body::tool(tool_profile(kind, &geometry(tool)), offset, style));
    let tip = offset + tool.stick_out.max(1.0);
    let cut = tool.cut_length.clamp(0.5, tool.stick_out.max(1.0));
    let mut dims = vec![
        Dimension { from: offset, to: tip, label: format!("Auskragung\n{}", mm(tool.stick_out)), column: 0 },
        Dimension { from: tip - cut, to: tip, label: format!("Schneide\n{}", mm(tool.cut_length)), column: 1 },
    ];
    if let Some(h) = holder {
        dims.push(Dimension { from: 0.0, to: h.gauge_length, label: format!("A\n{}", mm(h.gauge_length)), column: 0 });
        dims.push(Dimension { from: 0.0, to: tip, label: format!("L\n{}", mm(tip)), column: 2 });
    }
    let marks = vec![DiameterMark { at: tip, radius: tool.diameter / 2.0, label: format!("Ø {}", mm(tool.diameter)) }];
    (bodies, dims, marks)
}

fn tool_list(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let mut action = None;
    screen_box(ui, "Werkzeugtabelle", |ui| {
        if app.lib.tools.is_empty() {
            ui.label(RichText::new("Noch keine Werkzeuge – F1 legt eines an.").color(DIM));
        }
        ScrollArea::vertical().id_salt("tool-list").max_height(PANEL_HEIGHT - 60.0).auto_shrink([false, true]).show(
            ui,
            |ui| {
                for (index, tool) in app.lib.tools.iter().enumerate() {
                    let bad = !tool.problems().is_empty() || !tool_hints(tool, &app.lib.holders).is_empty();
                    let life = app.tool_usage.get(tool.number).life_state(tool.life_min);
                    let kind = ToolKind::from_text(&tool.kind).label();
                    let text = format!("T{:<4} {:<24} Ø{}", tool.number, kind, py_g(tool.diameter));
                    let selected = app.lib.tool_selected == Some(index);
                    let color = if life == LifeState::Exceeded {
                        RED
                    } else if bad || life == LifeState::Warn {
                        ORANGE
                    } else if selected {
                        YELLOW
                    } else {
                        TEXT
                    };
                    let mut label = RichText::new(text).monospace().color(color);
                    if selected {
                        label = label.strong();
                    }
                    let response = ui.selectable_label(selected, label);
                    let response = if tool.name.is_empty() { response } else { response.on_hover_text(&tool.name) };
                    if response.clicked() {
                        action = Some(ToolAction::Select(index));
                    }
                }
            },
        );
    });
    action
}

fn drag(ui: &mut Ui, value: &mut f64, max: f64, suffix: &str) {
    ui.add(egui::DragValue::new(value).speed(0.1).range(0.0..=max).max_decimals(3).suffix(suffix));
}

fn tool_form(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let mut action = None;
    let lib = &mut app.lib;
    let holders = &lib.holders;
    let Some(tool) = lib.tool_selected.and_then(|i| lib.tools.get_mut(i)) else {
        screen_box(ui, "Werkzeugdaten", |ui| {
            ui.label(RichText::new("Kein Werkzeug gewählt.").color(DIM));
        });
        return None;
    };
    screen_box(ui, &format!("Werkzeug T{}", tool.number), |ui| {
        egui::Grid::new("tool-form").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
            let label = |ui: &mut Ui, text: &str| {
                ui.label(RichText::new(text).monospace().color(DIM));
            };
            label(ui, "T-Nr.");
            ui.add(
                egui::DragValue::new(&mut tool.number).range(1..=deckellink_core::tooldb::MAX_TOOL_NUMBER).speed(0.2),
            );
            ui.end_row();
            label(ui, "Bezeichnung");
            ui.add(egui::TextEdit::singleline(&mut tool.name).desired_width(250.0));
            ui.end_row();
            label(ui, "Werkzeugart");
            let current = ToolKind::from_text(&tool.kind);
            egui::ComboBox::from_id_salt("tool-kind").width(250.0).selected_text(&tool.kind).show_ui(ui, |ui| {
                for kind in ToolKind::ALL {
                    if ui.selectable_label(current == kind && tool.kind == kind.label(), kind.label()).clicked() {
                        tool.kind = kind.label().into();
                        tool.cutting_material = deckellink_core::cutting::default_cutting_material(kind).into();
                        if tool.tip_angle <= 0.0 || current.default_tip_angle() > 0.0 {
                            tool.tip_angle = kind.default_tip_angle();
                        }
                    }
                }
            });
            ui.end_row();
            label(ui, "Halter (SK40)");
            let holder_text = holders.iter().find(|h| h.id == tool.holder_id).map_or_else(
                || if tool.holder_id.is_empty() { "– ohne –".into() } else { tool.holder_id.clone() },
                |h| h.name.clone(),
            );
            egui::ComboBox::from_id_salt("tool-holder").width(250.0).selected_text(holder_text).show_ui(ui, |ui| {
                if ui.selectable_label(tool.holder_id.is_empty(), "– ohne –").clicked() {
                    tool.holder_id.clear();
                }
                for h in holders {
                    if ui.selectable_label(tool.holder_id == h.id, &h.name).clicked() {
                        tool.holder_id = h.id.clone();
                    }
                }
            });
            ui.end_row();
            label(ui, "Durchmesser Ø");
            drag(ui, &mut tool.diameter, 500.0, " mm");
            ui.end_row();
            label(ui, "Schaft-Ø");
            drag(ui, &mut tool.shank_d, 200.0, " mm");
            ui.end_row();
            label(ui, "Schneidenlänge");
            drag(ui, &mut tool.cut_length, 500.0, " mm");
            ui.end_row();
            label(ui, "Auskraglänge");
            drag(ui, &mut tool.stick_out, 500.0, " mm");
            ui.end_row();
            if matches!(current, ToolKind::TorusMill) {
                label(ui, "Eckenradius");
                drag(ui, &mut tool.corner_radius, 50.0, " mm");
                ui.end_row();
            }
            if current.default_tip_angle() > 0.0 {
                label(ui, "Spitzenwinkel");
                drag(ui, &mut tool.tip_angle, 180.0, " °");
                ui.end_row();
            }
            label(ui, "Schneiden");
            ui.add(egui::DragValue::new(&mut tool.flutes).range(0..=99).speed(0.1));
            ui.end_row();
            label(ui, "Vorschub F");
            drag(ui, &mut tool.feed, 100_000.0, " mm/min");
            ui.end_row();
            label(ui, "Drehzahl S");
            ui.add(
                egui::DragValue::new(&mut tool.speed)
                    .speed(5.0)
                    .range(0.0..=100_000.0)
                    .max_decimals(0)
                    .suffix(" 1/min"),
            );
            ui.end_row();
            label(ui, "Länge L");
            ui.horizontal(|ui| {
                drag(ui, &mut tool.length, 2000.0, " mm");
                let holder = holders.iter().find(|h| h.id == tool.holder_id);
                if let Some(total) = computed_length(holder, tool.stick_out) {
                    if ui
                        .small_button(format!("= A + Auskragung ({})", py_g((total * 1000.0).round() / 1000.0)))
                        .on_hover_text("Länge aus Halter-Ausspannlänge A und Auskraglänge übernehmen")
                        .clicked()
                    {
                        action = Some(ToolAction::LengthFromHolder);
                    }
                }
            });
            ui.end_row();
            label(ui, "Schneidstoff");
            egui::ComboBox::from_id_salt("tool-cutting-material")
                .width(250.0)
                .selected_text(&tool.cutting_material)
                .show_ui(ui, |ui| {
                    for material in deckellink_core::cutting::CUTTING_MATERIALS {
                        ui.selectable_value(&mut tool.cutting_material, material.to_string(), material);
                    }
                });
            ui.end_row();
            label(ui, "Standzeit-Grenze");
            ui.add(
                egui::DragValue::new(&mut tool.life_min)
                    .speed(1.0)
                    .range(0.0..=100_000.0)
                    .max_decimals(0)
                    .suffix(" min"),
            )
            .on_hover_text("Schnittzeit bis zum Nachschleifen bzw. Wechsel; 0 = keine Überwachung");
            ui.end_row();
            label(ui, "Bemerkung");
            ui.add(egui::TextEdit::multiline(&mut tool.note).desired_rows(2).desired_width(250.0));
            ui.end_row();
        });
        ui.label(
            RichText::new(
                "Ø und L gehen in die Werkzeugtabelle (Simulator: Radius = Ø/2, Werkzeugdatei). Halter und Geometrie \
                 dienen der Darstellung.",
            )
            .size(11.5)
            .color(DIM),
        );
    });
    action
}

fn tool_display(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(tool) = app.lib.tool_selected.and_then(|i| app.lib.tools.get(i)).cloned() else { return };
    let holder = app.lib.holders.iter().find(|h| h.id == tool.holder_id).cloned();
    let kind = ToolKind::from_text(&tool.kind);
    screen_box(ui, &format!("3D-Ansicht – T{} {}", tool.number, kind.label()), |ui| {
        ui.horizontal(|ui| {
            ui.checkbox(&mut app.lib.view3d.tool_only, "nur Werkzeug (ohne Halter)");
            if holder.is_none() {
                ui.label(RichText::new("kein Halter zugeordnet").color(DIM));
            }
        });
        let shown = holder.as_ref().filter(|_| !app.lib.view3d.tool_only);
        let (bodies, dims, marks) = tool_bodies(&tool, shown);
        let size = Vec2::new(ui.available_width(), 330.0);
        ui_tool3d::view(ui, &mut app.lib.view3d, &bodies, &dims, &marks, size);
    });
    screen_box(ui, "Werkzeugdaten", |ui| {
        let mut rows: Vec<(&str, String)> = vec![
            ("Werkzeug", format!("T{} {} {}", tool.number, kind.label(), tool.name).trim().to_string()),
            (
                "Halter",
                holder.as_ref().map_or_else(
                    || "ohne Halter".into(),
                    |h| format!("{} (A = {}, {})", h.name, mm(h.gauge_length), h.clamp),
                ),
            ),
            ("Ø / Radius", format!("{} / {}", mm(tool.diameter), mm(tool.radius()))),
            ("Schneide/Auskr.", format!("{} / {}", mm(tool.cut_length), mm(tool.stick_out))),
        ];
        if let Some(total) = computed_length(holder.as_ref(), tool.stick_out) {
            rows.push(("L aus A + Auskr.", mm(total)));
        }
        rows.push(("Länge L (Tabelle)", if tool.length > 0.0 { mm(tool.length) } else { "nicht eingetragen".into() }));
        rows.push((
            "Schneiden/F/S",
            format!("{} / {} / {}", tool.flutes, number(tool.feed, "mm/min"), number(tool.speed, "1/min")),
        ));
        rows.push((
            "Schnittgeschw. vc",
            cutting_speed(&tool).map_or_else(|| "-".into(), |vc| format!("{vc:.0} m/min")),
        ));
        rows.push((
            "Vorschub/Zahn fz",
            feed_per_tooth(&tool).map_or_else(|| "-".into(), |fz| format!("{fz:.3} mm").replace('.', ",")),
        ));
        let usage = app.tool_usage.get(tool.number);
        rows.push(("Standzeit", life_text(&usage, tool.life_min)));
        if let Some(last) = usage.regrinds.last() {
            rows.push((
                "Letzter Nachschliff",
                format!(
                    "{}  Ø {} → {}  ({} Nachschliffe)",
                    last.timestamp.get(..10).unwrap_or(""),
                    py_g(last.diameter_before),
                    py_g(last.diameter_after),
                    usage.regrinds.len()
                ),
            ));
        }
        fields(ui, "tool-data", &rows);
        let mut problems: Vec<String> =
            tool.problems().into_iter().chain(tool_hints(&tool, &app.lib.holders)).collect();
        match usage.life_state(tool.life_min) {
            LifeState::Exceeded => {
                problems.push("Standzeit erreicht – Werkzeug prüfen, nachschleifen oder wechseln".into())
            }
            LifeState::Warn => problems.push("Standzeit zu mehr als 80 % verbraucht".into()),
            _ => {}
        }
        if problems.is_empty() {
            ui.label(RichText::new("Daten plausibel.").color(GREEN));
        } else {
            for problem in problems {
                ui.label(RichText::new(format!("! {problem}")).color(ORANGE));
            }
        }
    });
    let mut regrind = false;
    screen_box(ui, "Nachschliff / Ersatz", |ui| {
        let extras = &mut app.lib.tool_extras;
        ui.horizontal(|ui| {
            ui.label(RichText::new("neuer Ø").monospace().color(DIM));
            if extras.regrind_diameter <= 0.0 {
                extras.regrind_diameter = tool.diameter;
            }
            ui.add(
                egui::DragValue::new(&mut extras.regrind_diameter)
                    .speed(0.01)
                    .range(0.0..=500.0)
                    .max_decimals(3)
                    .suffix(" mm"),
            );
            ui.add(egui::TextEdit::singleline(&mut extras.regrind_note).hint_text("Bemerkung").desired_width(200.0));
            regrind = ui
                .button("Nachschliff eintragen")
                .on_hover_text("Einsatzzeit auf 0 setzen, Ø übernehmen und im Verlauf vermerken")
                .clicked();
        });
        ui.label(
            RichText::new(
                "Einsatzzeit = geschätzte Schnittzeit aus der Simulation: automatisch nach vollständigem Nachladebetrieb \
                 (real) und über „Gefertigt buchen“ in der Programmverwaltung.",
            )
            .size(11.5)
            .color(DIM),
        );
    });
    if regrind {
        app.push(Action::Lib(LibAction::Tool(ToolAction::Regrind)));
    }
}

fn minutes(seconds: f64) -> String {
    format!("{:.0} min", seconds / 60.0)
}

/// Short form for tables: "49/60 min (82 %)" or "49 min".
pub fn life_short(usage: &ToolUsage, limit_min: f64) -> String {
    if limit_min > 0.0 {
        format!(
            "{:.0}/{} min ({:.0} %)",
            usage.used_s / 60.0,
            py_g(limit_min),
            usage.used_s / (limit_min * 60.0) * 100.0
        )
    } else {
        format!("{:.0} min", usage.used_s / 60.0)
    }
}

/// "12 min von 60 min (20 %)".
pub fn life_text(usage: &ToolUsage, limit_min: f64) -> String {
    if limit_min > 0.0 {
        format!(
            "{} von {} min ({:.0} %), gesamt {}",
            minutes(usage.used_s),
            py_g(limit_min),
            usage.used_s / (limit_min * 60.0) * 100.0,
            minutes(usage.total_s)
        )
    } else {
        format!("{} seit Nachschliff, gesamt {} (keine Grenze)", minutes(usage.used_s), minutes(usage.total_s))
    }
}

fn cutting_view(app: &mut DeckelApp, ui: &mut Ui) {
    let mut remove = None;
    screen_box(ui, "Schnittdatentabelle (eigene Werte)", |ui| {
        message(ui, Tone::Warn, "Startwerte ohne Gewähr", |ui| {
            ui.label(
                "Die mitgelieferten Zeilen sind vorsichtige Lehrbuch-Startwerte, keine Herstellerangaben. Werte des \
                 Werkzeugherstellers und eigene Erfahrung eintragen. fz gilt bei Vollhartmetall/HSS für Ø 10 mm und wird \
                 mit dem Durchmesser skaliert; bei Wendeplatten unverändert.",
            );
        });
        if app.cutting_table.templates {
            ui.label(RichText::new("Startwerte – mit F4 als eigene Tabelle speichern.").color(ORANGE));
        }
        ScrollArea::vertical().id_salt("cutting-table").max_height(560.0).show(ui, |ui| {
            egui::Grid::new("cutting-grid").num_columns(7).striped(true).spacing([8.0, 3.0]).show(ui, |ui| {
                for title in ["Werkstoff", "Bearbeitung", "Schneidstoff", "vc m/min", "fz mm", "Bemerkung", ""] {
                    ui.label(RichText::new(title).monospace().color(YELLOW));
                }
                ui.end_row();
                for (index, row) in app.lib.cutting_rows.iter_mut().enumerate() {
                    ui.add_sized([170.0, 22.0], egui::TextEdit::singleline(&mut row.material));
                    egui::ComboBox::from_id_salt(("cut-op", index))
                        .width(130.0)
                        .selected_text(row.operation.label())
                        .show_ui(ui, |ui| {
                            for op in deckellink_core::cutting::Operation::ALL {
                                ui.selectable_value(&mut row.operation, op, op.label());
                            }
                        });
                    egui::ComboBox::from_id_salt(("cut-mat", index))
                        .width(140.0)
                        .selected_text(&row.cutting_material)
                        .show_ui(ui, |ui| {
                            for material in deckellink_core::cutting::CUTTING_MATERIALS {
                                ui.selectable_value(&mut row.cutting_material, material.to_string(), material);
                            }
                        });
                    ui.add(egui::DragValue::new(&mut row.vc).speed(1.0).range(0.0..=2000.0).max_decimals(1));
                    ui.add(egui::DragValue::new(&mut row.fz).speed(0.001).range(0.0..=5.0).max_decimals(3));
                    ui.add_sized([320.0, 22.0], egui::TextEdit::singleline(&mut row.note));
                    if ui.small_button("entf.").clicked() {
                        remove = Some(index);
                    }
                    ui.end_row();
                }
            });
        });
    });
    if let Some(index) = remove {
        app.push(Action::Lib(LibAction::Tool(ToolAction::CuttingRemove(index))));
    }
}

fn tool_form_column(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let action = tool_form(app, ui);
    calculator(app, ui).or(action)
}

/// Cutting data calculator for the selected tool.
fn calculator(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let tool = app.lib.tool_selected.and_then(|i| app.lib.tools.get(i)).cloned()?;
    let kind = ToolKind::from_text(&tool.kind);
    let operation = deckellink_core::cutting::Operation::of_kind(kind);
    let mut action = None;
    screen_box(ui, "Schnittdaten-Rechner", |ui| {
        let materials = app.cutting_table.materials();
        let extras = &mut app.lib.tool_extras;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Werkstoff").monospace().color(DIM));
            egui::ComboBox::from_id_salt("calc-material").width(170.0).selected_text(&extras.material).show_ui(
                ui,
                |ui| {
                    for material in &materials {
                        ui.selectable_value(&mut extras.material, material.clone(), material);
                    }
                },
            );
            if operation == deckellink_core::cutting::Operation::Tapping {
                if extras.pitch <= 0.0 {
                    extras.pitch = deckellink_core::cutting::metric_coarse_pitch(tool.diameter).unwrap_or(1.0);
                }
                ui.label(RichText::new("Steigung").monospace().color(DIM));
                ui.add(
                    egui::DragValue::new(&mut extras.pitch).speed(0.05).range(0.1..=10.0).max_decimals(3).suffix(" mm"),
                );
            }
        });
        let extras = app.lib.tool_extras.clone();
        match crate::tool_app::cutting_result(&tool, &app.cutting_table, &extras.material, extras.pitch) {
            Some((row, result)) => {
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {}: vc {} m/min{}",
                        row.material,
                        operation.label(),
                        row.cutting_material,
                        py_g(row.vc),
                        if result.fz > 0.0 { format!(", fz {:.3} mm", result.fz) } else { String::new() }
                    ))
                    .monospace()
                    .color(TEXT),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("S {} 1/min   F {} mm/min", py_g(result.speed), py_g(result.feed)))
                            .monospace()
                            .strong()
                            .color(YELLOW),
                    );
                    if ui.button("S und F übernehmen").clicked() {
                        action = Some(ToolAction::ApplyCutting);
                    }
                });
                ui.label(RichText::new(&result.explanation).size(11.5).color(DIM));
            }
            None => {
                ui.label(
                    RichText::new(format!(
                        "Keine Zeile für {} · {} in der Schnittdatentabelle.",
                        operation.label(),
                        tool.cutting_material
                    ))
                    .color(ORANGE),
                );
            }
        }
        ui.label(
            RichText::new(
                "Werte aus der eigenen Tabelle (Reiter Schnittdaten) – Startwerte, an Herstellerangaben anpassen.",
            )
            .size(11.5)
            .color(DIM),
        );
    });
    action
}

fn tools_view(app: &mut DeckelApp, ui: &mut Ui) {
    columns(app, ui, tool_list, tool_form_column, tool_display);
}

fn holder_list(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let mut action = None;
    screen_box(ui, "Haltertabelle", |ui| {
        if app.holder_table.templates {
            ui.label(RichText::new("Vorlagen – mit F4 als eigene Haltertabelle speichern.").color(ORANGE));
        }
        ScrollArea::vertical().id_salt("holder-list").max_height(PANEL_HEIGHT - 70.0).auto_shrink([false, true]).show(
            ui,
            |ui| {
                for (index, holder) in app.lib.holders.iter().enumerate() {
                    let selected = app.lib.holder_selected == Some(index);
                    let color = if !holder.problems().is_empty() {
                        RED
                    } else if selected {
                        YELLOW
                    } else {
                        TEXT
                    };
                    let text = RichText::new(format!("{}\n  {}", holder.id, holder.name)).monospace().color(color);
                    if ui.selectable_label(selected, text).clicked() {
                        action = Some(ToolAction::HolderSelect(index));
                    }
                }
            },
        );
    });
    action
}

fn holder_form(app: &mut DeckelApp, ui: &mut Ui) -> Option<ToolAction> {
    let Some(holder) = app.lib.holder_selected.and_then(|i| app.lib.holders.get_mut(i)) else {
        screen_box(ui, "Halterdaten", |ui| {
            ui.label(RichText::new("Kein Halter gewählt.").color(DIM));
        });
        return None;
    };
    screen_box(ui, "Halterdaten", |ui| {
        egui::Grid::new("holder-form").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
            let label = |ui: &mut Ui, text: &str| {
                ui.label(RichText::new(text).monospace().color(DIM));
            };
            label(ui, "Kennung");
            ui.add(egui::TextEdit::singleline(&mut holder.id).desired_width(250.0));
            ui.end_row();
            label(ui, "Bezeichnung");
            ui.add(egui::TextEdit::singleline(&mut holder.name).desired_width(250.0));
            ui.end_row();
            label(ui, "Bauart");
            egui::ComboBox::from_id_salt("holder-kind").width(250.0).selected_text(holder.kind.label()).show_ui(
                ui,
                |ui| {
                    for kind in HolderKind::ALL {
                        ui.selectable_value(&mut holder.kind, kind, kind.label());
                    }
                },
            );
            ui.end_row();
            label(ui, "Ausspannlänge A");
            drag(ui, &mut holder.gauge_length, 400.0, " mm");
            ui.end_row();
            label(ui, "Körper-Ø");
            drag(ui, &mut holder.body_d, 300.0, " mm");
            ui.end_row();
            label(ui, "Nasen-Ø");
            drag(ui, &mut holder.nose_d, 300.0, " mm");
            ui.end_row();
            label(ui, "Spannbereich");
            ui.add(egui::TextEdit::singleline(&mut holder.clamp).desired_width(250.0));
            ui.end_row();
            label(ui, "Bemerkung");
            ui.add(egui::TextEdit::multiline(&mut holder.note).desired_rows(2).desired_width(250.0));
            ui.end_row();
        });
        message(ui, Tone::Info, "Maße anpassen", |ui| {
            ui.label(format!(
                "Genormt ist nur der Steilkegel SK40 (7:24, Nenndurchmesser {} mm). A, Körper- und Nasen-Ø der \
                 Vorlagen sind typische Werte – am eigenen Halter nachmessen (A: Kegel-Messebene bis Stirnfläche). \
                 Die Darstellung ist schematisch.",
                py_g(SK40_GAUGE_D).replace('.', ",")
            ));
        });
    });
    None
}

fn holder_display(app: &mut DeckelApp, ui: &mut Ui) {
    let Some(holder) = app.lib.holder_selected.and_then(|i| app.lib.holders.get(i)).cloned() else { return };
    screen_box(ui, &format!("3D-Ansicht – {}", holder.name), |ui| {
        let bodies = [Body::holder(holder_profile(&holder))];
        let dims = [Dimension {
            from: 0.0,
            to: holder.gauge_length,
            label: format!("A\n{}", mm(holder.gauge_length)),
            column: 0,
        }];
        let marks = [DiameterMark {
            at: holder.gauge_length,
            radius: holder.nose_d / 2.0,
            label: format!("Ø {}", mm(holder.nose_d)),
        }];
        let size = Vec2::new(ui.available_width(), 420.0);
        ui_tool3d::view(ui, &mut app.lib.view3d, &bodies, &dims, &marks, size);
    });
    screen_box(ui, "Verwendung", |ui| {
        let users: Vec<String> = app
            .lib
            .tools
            .iter()
            .filter(|t| t.holder_id == holder.id)
            .map(|t| format!("T{} {}", t.number, ToolKind::from_text(&t.kind).label()))
            .collect();
        let rows = [
            ("Bauart", holder.kind.label().to_string()),
            ("Spannbereich", if holder.clamp.is_empty() { "-".into() } else { holder.clamp.clone() }),
            ("Werkzeuge", if users.is_empty() { "keine".into() } else { users.join(", ") }),
        ];
        fields(ui, "holder-data", &rows);
        for problem in holder.problems() {
            ui.label(RichText::new(format!("! {problem}")).color(RED));
        }
    });
}

fn holders_view(app: &mut DeckelApp, ui: &mut Ui) {
    columns(app, ui, holder_list, holder_form, holder_display);
}
