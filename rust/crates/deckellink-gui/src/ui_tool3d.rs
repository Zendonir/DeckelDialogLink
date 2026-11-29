//! 3D display of tools and holders: solids of revolution, rotated with the mouse,
//! shaded with a simple light and drawn back to front (painter's algorithm). The view is
//! schematic; dimension lines show the stored values.

use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

use deckellink_core::toolmodel::{Part, ProfilePoint, ToolKind};

use crate::theme::{DIM, SCREEN_LINE, TEXT, YELLOW};

const SEGMENTS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View3d {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Tool display without the holder (larger tool).
    pub tool_only: bool,
}

impl Default for View3d {
    fn default() -> Self {
        Self { yaw: 0.5, pitch: 0.32, zoom: 1.0, tool_only: false }
    }
}

/// Chip pockets / flutes of the cutting part (cut into the solid of revolution).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CutterStyle {
    Plain,
    /// Solid cutters and drills: flutes as grooves along a helix (`lead` = axial length of
    /// one turn, infinite for straight flutes).
    Helical {
        flutes: u32,
        lead: f32,
        depth: f32,
    },
    /// Taps and thread mills: thread rings plus straight flutes.
    Threaded {
        flutes: u32,
        ring: f32,
    },
    /// Indexable cutters: deep chip pockets with an insert at the leading edge of each pocket;
    /// inserts only below the axial position `zone_from`.
    Inserts {
        count: u32,
        zone_from: f32,
        depth: f32,
    },
}

impl CutterStyle {
    /// Style for a tool kind (`offset` = position of the holder nose face).
    pub fn for_tool(kind: ToolKind, flutes: u32, diameter: f64, offset: f64, stick_out: f64, cut: f64) -> Self {
        let tip = f(offset + stick_out.max(1.0));
        let cut = f(cut.clamp(0.5, stick_out.max(1.0)));
        // helix angle 30°: lead = π·D / tan(30°)
        let lead = (f(diameter) * std::f32::consts::PI * 1.732).max(1.0);
        if flutes == 0 {
            return CutterStyle::Plain;
        }
        match kind {
            ToolKind::EndMill | ToolKind::BallMill | ToolKind::TorusMill | ToolKind::SlotMill => {
                CutterStyle::Helical { flutes, lead, depth: 0.26 }
            }
            ToolKind::Drill | ToolKind::CenterDrill => CutterStyle::Helical { flutes, lead, depth: 0.32 },
            ToolKind::ChamferMill | ToolKind::Countersink | ToolKind::Reamer => {
                CutterStyle::Helical { flutes, lead: f32::INFINITY, depth: 0.2 }
            }
            ToolKind::Tap | ToolKind::ThreadMill => {
                CutterStyle::Threaded { flutes, ring: (f(diameter) * 0.15).max(0.5) }
            }
            ToolKind::FaceMill => CutterStyle::Inserts { count: flutes, zone_from: tip - cut * 0.3, depth: 0.36 },
            ToolKind::TSlotMill => CutterStyle::Inserts { count: flutes, zone_from: tip - cut, depth: 0.22 },
            ToolKind::BoringBar => CutterStyle::Inserts { count: 1, zone_from: tip - cut, depth: 0.0 },
        }
    }

    /// Phase of the angle `t` (and axial position `a`) within one flute or pocket, 0..1.
    fn phase(self, t: f32, a: f32) -> f32 {
        #[allow(clippy::cast_precision_loss)]
        let turn = |n: u32, lead: f32| {
            let axial = if lead.is_finite() { a / lead } else { 0.0 };
            ((t / std::f32::consts::TAU + axial) * n as f32).rem_euclid(1.0)
        };
        match self {
            CutterStyle::Plain => 0.5,
            CutterStyle::Helical { flutes, lead, .. } => turn(flutes, lead),
            CutterStyle::Threaded { flutes, .. } => turn(flutes, f32::INFINITY),
            CutterStyle::Inserts { count, .. } => turn(count, f32::INFINITY),
        }
    }

    /// Radius envelope at `(t, a)` as a factor of the outer radius.
    fn envelope(self, t: f32, a: f32) -> f32 {
        let p = self.phase(t, a);
        let groove = |width: f32, depth: f32| {
            if p < width {
                1.0 - depth * (std::f32::consts::PI * p / width).sin().max(0.0).sqrt()
            } else {
                1.0
            }
        };
        match self {
            CutterStyle::Plain => 1.0,
            CutterStyle::Helical { depth, .. } => groove(0.38, depth),
            CutterStyle::Threaded { ring, .. } => {
                let thread = 1.0 - 0.07 * (0.5 + 0.5 * (std::f32::consts::TAU * a / ring).cos());
                thread * groove(0.22, 0.3)
            }
            CutterStyle::Inserts { zone_from, depth, .. } => {
                if p < 0.28 {
                    groove(0.28, depth)
                } else if p < 0.42 && a >= zone_from - 1e-3 {
                    1.0
                } else {
                    0.92
                }
            }
        }
    }

    /// Insert (cutting material) at this position of an indexable cutter.
    fn insert_at(self, t: f32, a: f32) -> bool {
        match self {
            CutterStyle::Inserts { zone_from, .. } => {
                let p = self.phase(t, a);
                (0.28..0.42).contains(&p) && a >= zone_from - 1e-3
            }
            _ => true,
        }
    }

    fn axial_pitch(self, radius: f64) -> Option<f64> {
        match self {
            CutterStyle::Helical { lead, .. } if lead.is_finite() => Some((radius * 0.35).max(0.4)),
            CutterStyle::Threaded { ring, .. } => Some(f64::from(ring) / 4.0),
            _ => None,
        }
    }
}

/// Body of revolution. Profile points `(z, r)` with `z` along the axis (downwards on the
/// screen); `parts[i]` is the part of the segment from point `i` to `i + 1`.
#[derive(Debug, Clone)]
pub struct Body {
    pub profile: Vec<ProfilePoint>,
    pub parts: Vec<Part>,
    pub offset: f64,
    pub style: CutterStyle,
    /// Largest radius of the cutting part (reference for the pockets).
    pub outer: f64,
    /// Opacity 0..1 (1 = solid).
    pub alpha: f32,
}

impl Body {
    pub fn holder(profile: Vec<ProfilePoint>) -> Self {
        let parts = vec![Part::Holder; profile.len()];
        Self { profile, parts, offset: 0.0, style: CutterStyle::Plain, outer: 0.0, alpha: 1.0 }
    }

    pub fn tool(profile: Vec<(ProfilePoint, Part)>, offset: f64, style: CutterStyle) -> Self {
        let outer = profile.iter().filter(|(_, part)| *part == Part::Cutting).map(|((_, r), _)| *r).fold(0.0, f64::max);
        let parts = profile.iter().skip(1).map(|(_, part)| *part).collect();
        let profile = profile.into_iter().map(|(p, _)| p).collect();
        Self { profile, parts, offset, style, outer, alpha: 1.0 }
    }
}

/// Axial dimension (from/to along the axis, in the assembly coordinates).
#[derive(Debug, Clone)]
pub struct Dimension {
    pub from: f64,
    pub to: f64,
    pub label: String,
    /// Column to the right of the body (0 = nearest).
    pub column: u8,
}

/// Diameter label at an axial position.
#[derive(Debug, Clone)]
pub struct DiameterMark {
    pub at: f64,
    pub radius: f64,
    pub label: String,
}

fn base_color(part: Part) -> [f32; 3] {
    match part {
        Part::Holder => [0.62, 0.66, 0.71],
        Part::Shank => [0.80, 0.82, 0.85],
        Part::Cutting => [0.86, 0.69, 0.30],
    }
}

struct Projector {
    yaw: (f32, f32),
    pitch: (f32, f32),
}

impl Projector {
    fn new(view: &View3d) -> Self {
        Self { yaw: (view.yaw.sin(), view.yaw.cos()), pitch: (view.pitch.sin(), view.pitch.cos()) }
    }

    /// World (u, v, axial) -> view (x right, y down, depth towards the viewer).
    fn rotate(&self, [u, v, a]: [f32; 3]) -> [f32; 3] {
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        let x = u * cy - v * sy;
        let w = u * sy + v * cy;
        // pitch > 0: looking slightly from below the tool tip
        [x, a * cp - w * sp, a * sp + w * cp]
    }
}

#[allow(clippy::cast_possible_truncation)]
fn f(value: f64) -> f32 {
    value as f32
}

struct Quad {
    points: Vec<[f32; 3]>,
    depth: f32,
    color: Color32,
}

fn shade(rgb: [f32; 3], light: f32, darken: f32) -> Color32 {
    let k = (0.22 + 0.78 * light) * darken;
    let spec = (light.powi(24) * 0.35).min(0.35);
    let channel = |c: f32| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let value = ((c * k + spec).clamp(0.0, 1.0) * 255.0).round() as u8;
        value
    };
    let [r, g, b] = rgb;
    Color32::from_rgb(channel(r), channel(g), channel(b))
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Face normal of a polygon (quad: diagonals; triangle: two edges).
fn face_normal(points: &[[f32; 3]]) -> [f32; 3] {
    match points {
        [a, b, c, d] => cross(sub(*c, *a), sub(*d, *b)),
        [a, b, c] => cross(sub(*b, *a), sub(*c, *a)),
        _ => [0.0, 0.0, 0.0],
    }
}

const STEEL: [f32; 3] = [0.70, 0.72, 0.75];

/// Faces of the bodies, mapped by `map` (affine: body coordinates `(u, v, axial)` to view
/// coordinates `(x right, y down, depth towards the viewer)`), sorted back to front.
fn build_quads(bodies: &[Body], map: &dyn Fn([f32; 3]) -> [f32; 3]) -> Vec<Quad> {
    let origin = map([0.0, 0.0, 0.0]);
    let direction = |n: [f32; 3]| {
        let d = sub(map(n), origin);
        let len = dot(d, d).sqrt();
        if len > 1e-12 {
            [d[0] / len, d[1] / len, d[2] / len]
        } else {
            d
        }
    };
    let light = {
        let l = [-0.45_f32, -0.55, 0.70];
        let n = dot(l, l).sqrt();
        [l[0] / n, l[1] / n, l[2] / n]
    };
    let mut quads = Vec::new();
    for body in bodies {
        let outer = f(body.outer);
        for (index, pair) in body.profile.windows(2).enumerate() {
            let [(z0, r0), (z1, r1)] =
                [pair.first().copied().unwrap_or_default(), pair.get(1).copied().unwrap_or_default()];
            let (dz, dr) = (z1 - z0, r1 - r0);
            let length = dz.hypot(dr);
            if length < 1e-9 || (r0 < 1e-9 && r1 < 1e-9) {
                continue;
            }
            // outward normal in the (z, r) plane: the profile runs with the solid on its right
            let (nz, nr) = (f(-dr / length), f(dz / length));
            let part = body.parts.get(index).copied().unwrap_or(Part::Holder);
            let style = if part == Part::Cutting { body.style } else { CutterStyle::Plain };
            let side = nr.abs() > 0.5;
            let segments = if style == CutterStyle::Plain { SEGMENTS } else { SEGMENTS * 2 };
            #[allow(clippy::cast_precision_loss)]
            let step = std::f32::consts::TAU / segments as f32;
            // helical flutes and threads need axial subdivision
            let pieces = match style.axial_pitch(r0.max(r1)).filter(|_| side) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some(pitch) => (length / pitch).ceil().clamp(1.0, 80.0) as usize,
                None => 1,
            };
            for piece in 0..pieces {
                #[allow(clippy::cast_precision_loss)]
                let (u0, u1) = (piece as f64 / pieces as f64, (piece + 1) as f64 / pieces as f64);
                let (a0, a1) = (f(z0 + dz * u0 + body.offset), f(z0 + dz * u1 + body.offset));
                let (q0, q1) = (f(r0 + dr * u0), f(r0 + dr * u1));
                for segment in 0..segments {
                    #[allow(clippy::cast_precision_loss)]
                    let (t0, t1) = (segment as f32 * step, (segment + 1) as f32 * step);
                    let (tm, am) = ((t0 + t1) / 2.0, (a0 + a1) / 2.0);
                    // pockets: the radius is cut back to the envelope of the cutter
                    let world = |r: f32, t: f32, a: f32, cut: bool| {
                        let r = if cut { r.min(outer * style.envelope(t, a)) } else { r };
                        [r * t.cos(), r * t.sin(), a]
                    };
                    let corners = |cut: bool| {
                        let mut points = vec![world(q0, t0, a0, cut)];
                        if q0 > 1e-6 {
                            points.push(world(q0, t1, a0, cut));
                        }
                        points.push(world(q1, t1, a1, cut));
                        if q1 > 1e-6 {
                            points.push(world(q1, t0, a1, cut));
                        }
                        points
                    };
                    let plain = corners(false);
                    if plain.len() < 3 {
                        continue;
                    }
                    let analytic = [nr * tm.cos(), nr * tm.sin(), nz];
                    let (points, normal) = if style == CutterStyle::Plain {
                        (plain, analytic)
                    } else {
                        let cut = corners(true);
                        let sign = dot(face_normal(&plain), analytic).signum();
                        let n = face_normal(&cut);
                        let len = dot(n, n).sqrt();
                        let normal = if len > 1e-9 {
                            [n[0] * sign / len, n[1] * sign / len, n[2] * sign / len]
                        } else {
                            analytic
                        };
                        (cut, normal)
                    };
                    let normal = direction(normal);
                    if normal[2] <= 0.0 {
                        continue;
                    }
                    let points: Vec<[f32; 3]> = points.into_iter().map(map).collect();
                    #[allow(clippy::cast_precision_loss)]
                    let depth = points.iter().map(|p| p[2]).sum::<f32>() / points.len() as f32;
                    let lambert = dot(normal, light).max(0.0);
                    let rgb = match style {
                        CutterStyle::Inserts { .. } if !style.insert_at(tm, am) => STEEL,
                        _ => base_color(part),
                    };
                    // inside a flute or pocket a little darker for contrast
                    let darken = if style != CutterStyle::Plain && style.envelope(tm, am) < 0.97 { 0.8 } else { 1.0 };
                    quads.push(Quad { points, depth, color: shade(rgb, lambert, darken).gamma_multiply(body.alpha) });
                }
            }
        }
    }
    quads.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    quads
}

fn mesh_of(quads: &[Quad], to_screen: impl Fn([f32; 3]) -> Pos2) -> egui::epaint::Mesh {
    let mut mesh = egui::epaint::Mesh::default();
    for quad in quads {
        let Ok(base) = u32::try_from(mesh.vertices.len()) else { break };
        for p in &quad.points {
            mesh.colored_vertex(to_screen(*p), quad.color);
        }
        for k in 1..quad.points.len().saturating_sub(1) {
            let Ok(k) = u32::try_from(k) else { break };
            mesh.add_triangle(base, base + k, base + k + 1);
        }
    }
    mesh
}

/// Paint bodies with an affine map from body coordinates to screen pixels
/// (`[x, y, depth towards the viewer]`), e.g. into the simulator graphic.
pub fn paint_bodies(painter: &egui::Painter, bodies: &[Body], map: &dyn Fn([f32; 3]) -> [f32; 3]) {
    let quads = build_quads(bodies, map);
    painter.add(Shape::mesh(mesh_of(&quads, |p| Pos2::new(p[0], p[1]))));
}

/// Draw the bodies with dimension lines into a frame of `size`; drag rotates, the wheel
/// zooms, double click resets the view.
pub fn view(
    ui: &mut Ui,
    view: &mut View3d,
    bodies: &[Body],
    dimensions: &[Dimension],
    diameters: &[DiameterMark],
    size: Vec2,
) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.dragged() {
        let delta = response.drag_delta();
        view.yaw += delta.x * 0.01;
        view.pitch = (view.pitch + delta.y * 0.006).clamp(-1.2, 1.2);
    }
    if response.double_clicked() {
        *view = View3d { tool_only: view.tool_only, ..View3d::default() };
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            view.zoom = (view.zoom * (1.0 + scroll * 0.002)).clamp(0.4, 4.0);
        }
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(0x0b, 0x14, 0x22));
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0, SCREEN_LINE), egui::StrokeKind::Inside);
    let projector = Projector::new(view);
    let quads = build_quads(bodies, &|p| projector.rotate(p));
    // bounds of the whole assembly (all profile points on a coarse ring)
    let mut min = Vec2::splat(f32::MAX);
    let mut max = Vec2::splat(f32::MIN);
    for body in bodies {
        for (z, r) in &body.profile {
            for k in 0..16 {
                #[allow(clippy::cast_precision_loss)]
                let t = k as f32 / 16.0 * std::f32::consts::TAU;
                let p = projector.rotate([f(*r) * t.cos(), f(*r) * t.sin(), f(z + body.offset)]);
                min = min.min(Vec2::new(p[0], p[1]));
                max = max.max(Vec2::new(p[0], p[1]));
            }
        }
    }
    if quads.is_empty() || min.x > max.x {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "keine Geometrie", egui::FontId::monospace(13.0), DIM);
        return;
    }
    let columns = f32::from(dimensions.iter().map(|d| d.column).max().map_or(0, |c| c + 1));
    let label_space = 70.0 + columns * 96.0;
    let inner = Rect::from_min_max(rect.min + Vec2::new(18.0, 26.0), rect.max - Vec2::new(label_space, 30.0));
    let extent = (max - min).max(Vec2::splat(1.0));
    let scale = (inner.width() / extent.x).min(inner.height() / extent.y) * view.zoom;
    let center_world = (min + max) / 2.0;
    let center_screen = inner.center();
    let to_screen =
        |p: [f32; 3]| Pos2::new(p[0] - center_world.x, p[1] - center_world.y) * scale + center_screen.to_vec2();
    // one mesh without feathering: no seams between faces and no spikes at thin tips
    painter.add(Shape::mesh(mesh_of(&quads, to_screen)));
    // dimension lines along the axis (axis projects onto x = 0)
    let axis = |a: f64| to_screen(projector.rotate([0.0, 0.0, f(a)]));
    let right = to_screen([max.x, center_world.y, 0.0]).x + 14.0;
    let font = egui::FontId::monospace(12.0);
    for dim in dimensions {
        let x = right + f32::from(dim.column) * 96.0 + 10.0;
        let (p0, p1) = (axis(dim.from), axis(dim.to));
        let stroke = Stroke::new(1.0, YELLOW);
        for p in [p0, p1] {
            painter.line_segment([Pos2::new(p.x + 4.0, p.y), Pos2::new(x + 6.0, p.y)], Stroke::new(0.7, DIM));
        }
        painter.line_segment([Pos2::new(x, p0.y), Pos2::new(x, p1.y)], stroke);
        for (p, sign) in [(p0, 1.0_f32), (p1, -1.0)] {
            let dir = if p1.y >= p0.y { sign } else { -sign };
            painter.line_segment([Pos2::new(x, p.y), Pos2::new(x - 3.5, p.y + 7.0 * dir)], stroke);
            painter.line_segment([Pos2::new(x, p.y), Pos2::new(x + 3.5, p.y + 7.0 * dir)], stroke);
        }
        let middle = Pos2::new(x + 5.0, (p0.y + p1.y) / 2.0);
        painter.text(middle, egui::Align2::LEFT_CENTER, &dim.label, font.clone(), TEXT);
    }
    for mark in diameters {
        let c = axis(mark.at);
        let half = f(mark.radius) * scale;
        let y = c.y + 14.0;
        let stroke = Stroke::new(1.0, YELLOW);
        painter.line_segment([Pos2::new(c.x - half, y), Pos2::new(c.x + half, y)], stroke);
        for (x, dir) in [(c.x - half, 1.0_f32), (c.x + half, -1.0)] {
            painter.line_segment([Pos2::new(x, y), Pos2::new(x + 6.0 * dir, y - 3.0)], stroke);
            painter.line_segment([Pos2::new(x, y), Pos2::new(x + 6.0 * dir, y + 3.0)], stroke);
        }
        painter.text(Pos2::new(c.x, y + 3.0), egui::Align2::CENTER_TOP, &mark.label, font.clone(), TEXT);
    }
    painter.text(
        rect.left_top() + Vec2::new(8.0, 6.0),
        egui::Align2::LEFT_TOP,
        "Ziehen: drehen · Mausrad: zoomen · Doppelklick: zurücksetzen",
        egui::FontId::proportional(11.5),
        DIM,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use deckellink_core::toolmodel::{default_holders, holder_profile, tool_profile, ToolGeometry};

    #[test]
    fn quads_are_built_for_all_kinds() {
        let g = ToolGeometry {
            diameter: 10.0,
            cut_length: 22.0,
            stick_out: 40.0,
            shank_d: 10.0,
            corner_radius: 1.0,
            tip_angle: 0.0,
        };
        let holder = default_holders().remove(0);
        for kind in ToolKind::ALL {
            let bodies = [
                Body::holder(holder_profile(&holder)),
                Body::tool(
                    tool_profile(kind, &g),
                    holder.gauge_length,
                    CutterStyle::for_tool(kind, 4, 10.0, holder.gauge_length, 40.0, 22.0),
                ),
            ];
            let projector = Projector::new(&View3d::default());
            let quads = build_quads(&bodies, &|p| projector.rotate(p));
            assert!(quads.len() > 200, "{kind:?}");
            assert!(quads.windows(2).all(|w| w[0].depth <= w[1].depth));
        }
    }
}
