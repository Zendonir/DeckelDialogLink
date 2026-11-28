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
        ] {
            let mark = if dirty { " *" } else { "" };
            let text = RichText::new(format!("{label} ({count}){mark}")).monospace().size(15.0);
            if ui.selectable_label(app.lib.tools_view == view, text).clicked() {
                action = Some(ToolAction::View(view));
            }
        }
        if app.tools_dirty() || app.holders_dirty() {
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

fn tool_bodies(tool: &Tool, holder: Option<&Holder>) -> (Vec<Body>, Vec<Dimension>, Vec<DiameterMark>) {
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
                    let kind = ToolKind::from_text(&tool.kind).label();
                    let text = format!("T{:<4} {:<24} Ø{}", tool.number, kind, py_g(tool.diameter));
                    let selected = app.lib.tool_selected == Some(index);
                    let color = if bad {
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
            ui.add(egui::DragValue::new(&mut tool.number).range(1..=9999).speed(0.2));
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
        fields(ui, "tool-data", &rows);
        let problems: Vec<String> = tool.problems().into_iter().chain(tool_hints(&tool, &app.lib.holders)).collect();
        if problems.is_empty() {
            ui.label(RichText::new("Daten plausibel.").color(GREEN));
        } else {
            for problem in problems {
                ui.label(RichText::new(format!("! {problem}")).color(ORANGE));
            }
        }
    });
}

fn tools_view(app: &mut DeckelApp, ui: &mut Ui) {
    columns(app, ui, tool_list, tool_form, tool_display);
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
