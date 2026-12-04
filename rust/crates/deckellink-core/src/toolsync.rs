//! Comparison of DeckelLink's tool table with the tool table `%TT` of the control and the file
//! to write it back. Only the values observed in a real `%TT` are touched (number `TT<n>`,
//! radius `R`, length `L`, name in brackets, see
//! [`crate::tooldb::ToolExportTemplate::observed_dialog11`]); every other part of a line the
//! control wrote (`I/M:M`, `S0`, unknown fields) stays exactly as it was. Tools that exist only
//! in the control are kept; tools only in DeckelLink are added with the template line.

use crate::tooldb::{
    append_d11_end, fmt_number, parse_tool_file, MeasuredTool, Tool, ToolDataError, ToolExportTemplate,
};

/// How a tool compares between DeckelLink and the control.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncState {
    Same,
    /// Differences as text ("L 160 → 161").
    Different(Vec<String>),
    OnlyCnc,
    OnlyPc,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncRow {
    pub number: i64,
    pub cnc: Option<MeasuredTool>,
    pub pc: Option<Tool>,
    pub state: SyncState,
}

fn template_or_observed(template: &ToolExportTemplate) -> ToolExportTemplate {
    if template.configured() {
        template.clone()
    } else {
        ToolExportTemplate::observed_dialog11()
    }
}

fn differs(a: f64, b: f64) -> bool {
    (a - b).abs() > 0.0005
}

/// Compare `tools` with the tool table file of the control (sorted by number).
pub fn compare(cnc_file: &[u8], tools: &[Tool], template: &ToolExportTemplate) -> Result<Vec<SyncRow>, ToolDataError> {
    let mut cnc = parse_table(cnc_file);
    if cnc.is_empty() {
        // a user-defined layout without R/L words
        cnc = parse_tool_file(cnc_file, &template_or_observed(template)).unwrap_or_default();
    }
    let mut numbers: Vec<i64> = cnc.iter().map(|t| t.number).chain(tools.iter().map(|t| t.number)).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let mut rows = Vec::new();
    for number in numbers {
        let c = cnc.iter().find(|t| t.number == number).cloned();
        let p = tools.iter().find(|t| t.number == number).cloned();
        let state = match (&c, &p) {
            (Some(c), Some(p)) => {
                let mut diff = Vec::new();
                if let Some(l) = c.length.filter(|l| differs(*l, p.length)) {
                    diff.push(format!("L {} → {}", fmt_number(l), fmt_number(p.length)));
                }
                if let Some(r) = c.radius.filter(|r| differs(*r, p.radius())) {
                    diff.push(format!("R {} → {}", fmt_number(r), fmt_number(p.radius())));
                }
                if let Some(n) = c.name.as_ref().filter(|n| !p.name.is_empty() && **n != p.name) {
                    diff.push(format!("Name „{n}“ → „{}“", p.name));
                }
                if diff.is_empty() {
                    SyncState::Same
                } else {
                    SyncState::Different(diff)
                }
            }
            (Some(_), None) => SyncState::OnlyCnc,
            _ => SyncState::OnlyPc,
        };
        rows.push(SyncRow { number, cnc: c, pc: p, state });
    }
    if rows.is_empty() {
        return Err(ToolDataError("Weder in DeckelLink noch in der Steuerung Werkzeuge.".into()));
    }
    Ok(rows)
}

/// Tools of a `%TT` of the control, read field by field: `TT<n>`, `R<radius>`, `L<length>`,
/// name in brackets; unknown words are ignored.
pub fn parse_table(file: &[u8]) -> Vec<MeasuredTool> {
    let text = crate::library::decode_ascii(file);
    let mut out: Vec<MeasuredTool> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let Some(number) = line_number(line) else { continue };
        let (fields, name) = match line.find('(') {
            Some(at) => (line.get(..at).unwrap_or_default(), line.get(at + 1..)),
            None => (line, None),
        };
        let value = |prefix: char| {
            fields
                .split_whitespace()
                .filter_map(|w| w.strip_prefix(prefix).filter(|v| is_number(v)))
                .find_map(|v| v.replace(',', ".").parse::<f64>().ok())
        };
        let name = name.map(|n| n.trim_end().trim_end_matches(')').trim().to_string()).filter(|n| !n.is_empty());
        out.retain(|t| t.number != number);
        out.push(MeasuredTool {
            number,
            length: value('L'),
            radius: value('R'),
            diameter: None,
            name,
            line: index + 1,
        });
    }
    out.sort_by_key(|t| t.number);
    out
}

/// Meaning of the words of a tool line, as the tool screen of the FP2A labels them (observed
/// on 2026-12-04: `T2 I/M:M R2 L110.112 (fRAESER) FE20 FEU200 FZ300 FZU200 S3000 X1 Y2 Z3`
/// is shown as Werkzeug T2, M/I M, Kommentar, Radius, Laenge, F-Ebene, F-Ebene/U,
/// F-Zustellung, F-Zustellung/U, Drehzahl, Versatz X/Y/Z). Code, label, unit.
pub const TOOL_FIELDS: [(&str, &str, &str); 12] = [
    ("I/M:", "M/I", ""),
    ("R", "Radius", "mm"),
    ("L", "Länge", "mm"),
    ("FEU", "F-Ebene/U", ""),
    ("FE", "F-Ebene", ""),
    ("FZU", "F-Zustellung/U", ""),
    ("FZ", "F-Zustellung", ""),
    ("S", "Drehzahl", "1/min"),
    ("X", "Versatz X", "mm"),
    ("Y", "Versatz Y", "mm"),
    ("Z", "Versatz Z", "mm"),
    ("T", "Werkzeug", ""),
];

/// One tool line of `%TT` (`TT1 …`) or of a program tool table `%10*T` (`T2 …`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolLine {
    pub number: i64,
    /// (code, label, value with unit) in the order of the line; unknown words with code "".
    pub fields: Vec<(String, String, String)>,
    /// Text in brackets (comment/name).
    pub comment: String,
}

impl ToolLine {
    /// Value of a field by code (`S`, `FE`), as written.
    pub fn value(&self, code: &str) -> Option<&str> {
        self.fields.iter().find(|(c, _, _)| c == code).map(|(_, _, v)| v.as_str())
    }

    /// Short text, e.g. `R2 L110.112 S3000 FE20 FZ300`.
    pub fn short(&self) -> String {
        self.fields
            .iter()
            .filter(|(c, _, _)| matches!(c.as_str(), "R" | "L" | "S" | "FE" | "FZ"))
            .map(|(c, _, v)| format!("{c}{}", v.split_whitespace().next().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Fields of a tool line (`TT1 …` or `T2 …`); `None` for other lines.
pub fn tool_line(line: &str) -> Option<ToolLine> {
    let line = line.trim();
    let rest = line.strip_prefix("TT").or_else(|| line.strip_prefix('T'))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let number: i64 = digits.parse().ok()?;
    let mut out = ToolLine { number, ..ToolLine::default() };
    // comment in brackets (anywhere in the line), the rest are words
    let mut words = String::new();
    let mut depth = 0usize;
    for ch in rest.get(digits.len()..).unwrap_or_default().chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => out.comment.push(ch),
            _ => words.push(ch),
        }
    }
    out.comment = out.comment.trim().to_string();
    for word in words.split_whitespace() {
        let known = TOOL_FIELDS.iter().filter(|(code, _, _)| *code != "T").find_map(|(code, label, unit)| {
            let value = word.strip_prefix(code)?;
            let numeric = is_number(value);
            (numeric || *code == "I/M:").then(|| {
                let shown = if unit.is_empty() { value.to_string() } else { format!("{value} {unit}") };
                ((*code).to_string(), (*label).to_string(), shown)
            })
        });
        out.fields.push(known.unwrap_or_else(|| (String::new(), "unbekannt".into(), word.to_string())));
    }
    Some(out)
}

/// All tool lines of a file (`%TT` or a program with `%10*T`).
pub fn tool_lines(file: &[u8]) -> Vec<ToolLine> {
    crate::library::decode_ascii(file).lines().filter_map(tool_line).collect()
}

/// Differences of the tool values between the `%TT` that was sent and the one read back
/// (number, R, L, name; formatting is ignored). Empty = same values. German text per tool.
pub fn table_differences(sent: &[u8], back: &[u8]) -> Vec<String> {
    let sent = parse_table(sent);
    let back = parse_table(back);
    let mut numbers: Vec<i64> = sent.iter().chain(back.iter()).map(|t| t.number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let value = |v: Option<f64>| v.map_or_else(|| "–".to_string(), fmt_number);
    let mut out = Vec::new();
    for number in numbers {
        let s = sent.iter().find(|t| t.number == number);
        let b = back.iter().find(|t| t.number == number);
        match (s, b) {
            (Some(s), Some(b)) => {
                let mut diff = Vec::new();
                let changed = |x: Option<f64>, y: Option<f64>| match (x, y) {
                    (Some(x), Some(y)) => differs(x, y),
                    (x, y) => x.is_some() != y.is_some(),
                };
                if changed(s.length, b.length) {
                    diff.push(format!("L gesendet {}, Steuerung {}", value(s.length), value(b.length)));
                }
                if changed(s.radius, b.radius) {
                    diff.push(format!("R gesendet {}, Steuerung {}", value(s.radius), value(b.radius)));
                }
                if s.name != b.name {
                    diff.push(format!(
                        "Name gesendet „{}“, Steuerung „{}“",
                        s.name.clone().unwrap_or_default(),
                        b.name.clone().unwrap_or_default()
                    ));
                }
                if !diff.is_empty() {
                    out.push(format!("T{number}: {}", diff.join(", ")));
                }
            }
            (Some(_), None) => out.push(format!("T{number} fehlt in der Steuerung")),
            (None, Some(_)) => out.push(format!("T{number} zusätzlich in der Steuerung")),
            (None, None) => {}
        }
    }
    out
}

/// Tool number of a line `TT<n> …`.
fn line_number(line: &str) -> Option<i64> {
    let rest = line.trim_start().strip_prefix("TT")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn is_number(text: &str) -> bool {
    let t = text.strip_prefix(['+', '-']).unwrap_or(text);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',')
}

/// Line of the control with R, L and name of `tool`; everything else unchanged.
fn update_line(line: &str, tool: &Tool) -> String {
    let (fields, name) = match line.find('(') {
        Some(at) => (line.get(..at).unwrap_or_default(), line.get(at..).map(str::trim_end)),
        None => (line.trim_end(), None),
    };
    let words: Vec<String> = fields
        .split_whitespace()
        .map(|w| {
            if w.strip_prefix('R').is_some_and(is_number) {
                format!("R{}", fmt_number(tool.radius()))
            } else if w.strip_prefix('L').is_some_and(is_number) {
                format!("L{}", fmt_number(tool.length))
            } else {
                w.to_string()
            }
        })
        .collect();
    let mut out = words.join(" ");
    match (name, tool.name.is_empty()) {
        (_, false) => out.push_str(&format!(" ({})", tool.name)),
        (Some(n), true) => {
            out.push(' ');
            out.push_str(n);
        }
        (None, true) => {}
    }
    out
}

fn template_line(tool: &Tool, template: &ToolExportTemplate) -> String {
    let values = [
        ("{T}", tool.number.to_string()),
        ("{NAME}", tool.name.clone()),
        ("{R}", fmt_number(tool.radius())),
        ("{D}", fmt_number(tool.diameter)),
        ("{L}", fmt_number(tool.length)),
        ("{Z}", tool.flutes.to_string()),
        ("{F}", fmt_number(tool.feed)),
        ("{S}", fmt_number(tool.speed)),
        ("{TYP}", tool.kind.clone()),
    ];
    let mut text = template.line.clone();
    for (key, value) in values {
        text = text.replace(key, &value);
    }
    text
}

/// New `%TT` for the control: the lines of `cnc_file` (if any) with the values of `tools`,
/// plus the tools the control does not have; closed with `?` and the checksum.
pub fn merged_file(
    cnc_file: Option<&[u8]>,
    tools: &[Tool],
    template: &ToolExportTemplate,
) -> Result<Vec<u8>, ToolDataError> {
    let template = template_or_observed(template);
    let text = cnc_file.map(crate::library::decode_ascii).unwrap_or_default();
    let mut lines: Vec<String> = vec!["%TT".into()];
    let mut seen: Vec<i64> = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("%TT") {
            in_table = true;
            continue;
        }
        if !in_table {
            continue;
        }
        if trimmed == "?" {
            break;
        }
        if trimmed.is_empty() {
            continue;
        }
        match line_number(line) {
            Some(n) => {
                seen.push(n);
                match tools.iter().find(|t| t.number == n) {
                    Some(tool) => lines.push(update_line(line, tool)),
                    None => lines.push(line.trim_end().to_string()),
                }
            }
            None => lines.push(line.trim_end().to_string()),
        }
    }
    let mut new: Vec<&Tool> = tools.iter().filter(|t| !seen.contains(&t.number)).collect();
    new.sort_by_key(|t| t.number);
    lines.extend(new.into_iter().map(|t| template_line(t, &template)));
    if lines.len() == 1 {
        return Err(ToolDataError("Werkzeugtabelle ist leer.".into()));
    }
    let body = lines.join("\r\n") + "\r\n";
    if !body.is_ascii() {
        return Err(ToolDataError(
            "Die Werkzeugtabelle enthält Zeichen außerhalb von 7-Bit-ASCII (z. B. Umlaute).".into(),
        ));
    }
    Ok(append_d11_end(body.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CNC: &[u8] =
        b"4\r\n\r\n%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster) \r\nTT7 I/M:M R5 L90 S1 (Bohrer)\r\n?\r\n0819\r\n\x04";

    fn tool(n: i64, name: &str, d: f64, l: f64) -> Tool {
        let mut t = Tool::new(n);
        t.name = name.into();
        t.diameter = d;
        t.length = l;
        t
    }

    #[test]
    fn compare_shows_all_states() {
        let tools = [tool(1, "3D Taster", 8.0, 161.5), tool(12, "Fraeser D5", 5.0, 98.25)];
        let rows = compare(CNC, &tools, &ToolExportTemplate::default()).unwrap();
        assert_eq!(rows.iter().map(|r| r.number).collect::<Vec<_>>(), vec![1, 7, 12]);
        assert_eq!(rows[0].state, SyncState::Different(vec!["L 160 → 161.5".into()]));
        assert_eq!(rows[1].state, SyncState::OnlyCnc);
        assert_eq!(rows[2].state, SyncState::OnlyPc);
    }

    #[test]
    fn merged_file_keeps_unknown_fields_and_adds_new_tools() {
        let tools = [tool(1, "3D Taster", 8.0, 161.5), tool(12, "Fraeser D5", 5.0, 98.25)];
        let file = merged_file(Some(CNC), &tools, &ToolExportTemplate::default()).unwrap();
        let body = "%TT\r\nTT1 I/M:M R4 L161.5 S0 (3D Taster)\r\nTT7 I/M:M R5 L90 S1 (Bohrer)\r\nTT12 I/M:M R2.5 L98.25 S0 (Fraeser D5)\r\n";
        assert_eq!(file, append_d11_end(body.as_bytes()));
        // unchanged table → same values as the control
        let same = [tool(1, "3D Taster", 8.0, 160.0)];
        let file = merged_file(Some(CNC), &same, &ToolExportTemplate::default()).unwrap();
        assert!(String::from_utf8_lossy(&file).contains("TT1 I/M:M R4 L160 S0 (3D Taster)\r\n"));
        // without a table of the control the template is used
        let file = merged_file(None, &same, &ToolExportTemplate::default()).unwrap();
        assert!(file.starts_with(b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\n?\r\n"));
        assert!(merged_file(None, &[], &ToolExportTemplate::default()).is_err());
    }

    #[test]
    fn table_differences_ignore_formatting() {
        let sent = b"%TT\r\nTT1 R4 L160 (3D Taster)\r\nTT2 R2 L90 (Bohrer)\r\n?\r\n0000\r\n";
        let same = b"\r\n\r\n%TT\r\nTT1 I/M:M R4.000 L160 S0 (3D Taster) \r\nTT2 I/M:M R2 L90 S0 (Bohrer) \r\n?\r\n0819\r\n\x04";
        assert!(table_differences(sent, same).is_empty());
        let other = b"%TT\r\nTT1 I/M:M R4 L161 S0 (3D Taster) \r\nTT3 R1 L1\r\n?\r\n";
        let diff = table_differences(sent, other);
        assert_eq!(diff.len(), 3, "{diff:?}");
        assert!(diff[0].starts_with("T1: L gesendet 160, Steuerung 161"));
        assert_eq!(diff[1], "T2 fehlt in der Steuerung");
        assert_eq!(diff[2], "T3 zusätzlich in der Steuerung");
    }

    #[test]
    fn tool_line_fields_as_on_the_tool_screen() {
        let t = tool_line("T2 I/M:M R2 L110.112 (fRAESER) FE20 FEU200 FZ300 FZU200 S3000 X1 Y2 Z3 ").unwrap();
        assert_eq!(t.number, 2);
        assert_eq!(t.comment, "fRAESER");
        let labels: Vec<&str> = t.fields.iter().map(|(_, l, _)| l.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "M/I",
                "Radius",
                "Länge",
                "F-Ebene",
                "F-Ebene/U",
                "F-Zustellung",
                "F-Zustellung/U",
                "Drehzahl",
                "Versatz X",
                "Versatz Y",
                "Versatz Z"
            ]
        );
        assert_eq!(t.value("FEU"), Some("200"));
        assert_eq!(t.value("L"), Some("110.112 mm"));
        assert_eq!(t.value("I/M:"), Some("M"));
        assert_eq!(t.short(), "R2 L110.112 FE20 FZ300 S3000");
        let tt = tool_line("TT1 I/M:M R4 L160 S0 (3D Taster) ").unwrap();
        assert_eq!((tt.number, tt.comment.as_str(), tt.value("S")), (1, "3D Taster", Some("0 1/min")));
        assert!(tool_line("%TT").is_none());
        assert!(tool_line("?").is_none());
        let file = b"%10*T\r\nT2 R2 L1\r\n?\r\n0000\r\n";
        assert_eq!(tool_lines(file).len(), 1);
        assert_eq!(tool_line("T5 Q7").unwrap().fields[0].1, "unbekannt");
    }
}
