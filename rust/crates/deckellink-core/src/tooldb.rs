//! Tool management ("Werkzeugverwaltung").
//!
//! The tool table is kept on the PC (`tools.json`, same format as the Python version).
//! It feeds the simulator and the tool check of programs. The format in which the
//! DIALOG 11 reads or outputs tool data is NOT known; a tool file for the machine can
//! therefore only be produced from a user-defined template (marked unverified) - or a
//! tool file received from the machine is resent unchanged.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};

use crate::profilestore::backup_file;
use crate::storage::atomic_write;

pub const TOOL_FILE: &str = "tools.json";
/// Largest tool number accepted (plausibility only; the limit of the DIALOG 11 is not
/// verified - general tool memory uses e.g. TT11641).
pub const MAX_TOOL_NUMBER: i64 = 99_999;
pub const PLACEHOLDERS: [&str; 9] = ["{T}", "{NAME}", "{R}", "{D}", "{L}", "{Z}", "{F}", "{S}", "{TYP}"];

/// Invalid tool data or template (German message).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ToolDataError(pub String);

/// Python `repr(float)`.
pub fn py_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let sci = format!("{value:e}");
    let (mantissa, exponent) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if negative { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let count = i32::try_from(digits.len()).unwrap_or(0);
        let text = if exp < 0 {
            let zeros = "0".repeat(usize::try_from(-exp - 1).unwrap_or(0));
            format!("0.{zeros}{digits}")
        } else if exp + 1 >= count {
            let zeros = "0".repeat(usize::try_from(exp + 1 - count).unwrap_or(0));
            format!("{digits}{zeros}.0")
        } else {
            let split = usize::try_from(exp + 1).unwrap_or(0);
            format!("{}.{}", digits.get(..split).unwrap_or(""), digits.get(split..).unwrap_or(""))
        };
        return format!("{sign}{text}");
    }
    let (first, rest) = digits.split_at(digits.len().min(1));
    let mantissa = if rest.is_empty() { first.to_string() } else { format!("{first}.{rest}") };
    format!("{sign}{mantissa}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub number: i64,
    pub name: String,
    pub kind: String,
    pub diameter: f64,
    pub length: f64,
    pub flutes: i64,
    pub feed: f64,
    pub speed: f64,
    pub note: String,
    /// Cutting length and stick-out (mm, e.g. from CamCraft); only used by DeckelLink, not
    /// part of the tool file for the machine.
    pub cut_length: f64,
    pub stick_out: f64,
    /// Further values of the tool screen of the control (see
    /// [`crate::toolsync::TOOL_FIELDS`]); `feed` is F-Ebene `FE` (mm/min), `speed` the
    /// Drehzahl `S`. `inch` = `I/M:I` (inch) instead of `I/M:M` (metric).
    pub inch: bool,
    /// F-Ebene/U `FEU` (mm/U).
    pub feed_rev: f64,
    /// F-Zustellung `FZ` (mm/min).
    pub feed_depth: f64,
    /// F-Zustellung/U `FZU` (mm/U).
    pub feed_depth_rev: f64,
    /// Versatz X, Y, Z (mm).
    pub offset: [f64; 3],
}

impl Tool {
    pub fn new(number: i64) -> Self {
        Self {
            number,
            name: String::new(),
            kind: "Fräser".into(),
            diameter: 10.0,
            length: 0.0,
            flutes: 0,
            feed: 0.0,
            speed: 0.0,
            note: String::new(),
            cut_length: 0.0,
            stick_out: 0.0,
            inch: false,
            feed_rev: 0.0,
            feed_depth: 0.0,
            feed_depth_rev: 0.0,
            offset: [0.0; 3],
        }
    }

    pub fn radius(&self) -> f64 {
        self.diameter / 2.0
    }

    pub fn problems(&self) -> Vec<String> {
        let n = self.number;
        let mut out = Vec::new();
        if n <= 0 || n > MAX_TOOL_NUMBER {
            out.push(format!("T{n}: Werkzeugnummer muss zwischen 1 und {MAX_TOOL_NUMBER} liegen"));
        }
        if !self.diameter.is_finite() || self.diameter < 0.0 || self.diameter > 1000.0 {
            out.push(format!("T{n}: Durchmesser {} ist unplausibel", py_repr(self.diameter)));
        }
        if !self.length.is_finite() || self.length.abs() > 2000.0 {
            out.push(format!("T{n}: Länge {} ist unplausibel", py_repr(self.length)));
        }
        let rates = [self.feed, self.speed, self.feed_rev, self.feed_depth, self.feed_depth_rev];
        if rates.iter().any(|v| *v < 0.0) || self.flutes < 0 {
            out.push(format!("T{n}: negative Werte sind nicht zulässig"));
        }
        out
    }

    pub fn to_json(&self) -> Value {
        json!({
            "number": self.number,
            "name": self.name,
            "kind": self.kind,
            "diameter": self.diameter,
            "length": self.length,
            "flutes": self.flutes,
            "feed": self.feed,
            "speed": self.speed,
            "note": self.note,
            "cut_length": self.cut_length,
            "stick_out": self.stick_out,
            "inch": self.inch,
            "feed_rev": self.feed_rev,
            "feed_depth": self.feed_depth,
            "feed_depth_rev": self.feed_depth_rev,
            "offset_x": self.offset[0],
            "offset_y": self.offset[1],
            "offset_z": self.offset[2],
        })
    }

    fn from_json(item: &Value) -> Result<Tool, String> {
        let object = item.as_object().ok_or_else(|| "Eintrag ist kein Objekt".to_string())?;
        let int = |key: &str| -> Result<Option<i64>, String> {
            match object.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => n
                    .as_i64()
                    .or_else(|| n.as_f64().map(crate::sim::py_int))
                    .map(Some)
                    .ok_or_else(|| format!("{key}: {n}")),
                Some(Value::String(s)) => s.trim().parse::<i64>().map(Some).map_err(|_| format!("{key}: '{s}'")),
                Some(Value::Bool(b)) => Ok(Some(i64::from(*b))),
                Some(other) => Err(format!("{key}: {other}")),
            }
        };
        let float = |key: &str| -> Result<Option<f64>, String> {
            match object.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => n.as_f64().map(Some).ok_or_else(|| format!("{key}: {n}")),
                Some(Value::String(s)) => s.trim().parse::<f64>().map(Some).map_err(|_| format!("{key}: '{s}'")),
                Some(Value::Bool(b)) => Ok(Some(f64::from(u8::from(*b)))),
                Some(other) => Err(format!("{key}: {other}")),
            }
        };
        let text = |key: &str| -> Option<String> {
            object.get(key).map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
        };
        let number = int("number")?.ok_or_else(|| "Werkzeug ohne Nummer".to_string())?;
        let defaults = Tool::new(number);
        // display geometry is optional and tolerant (unreadable values fall back)
        let geometry = |key: &str, default: f64| -> f64 {
            float(key).ok().flatten().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(default)
        };
        Ok(Tool {
            number,
            name: text("name").unwrap_or(defaults.name),
            kind: text("kind").unwrap_or(defaults.kind),
            diameter: float("diameter")?.unwrap_or(defaults.diameter),
            length: float("length")?.unwrap_or(defaults.length),
            flutes: int("flutes")?.unwrap_or(defaults.flutes),
            feed: float("feed")?.unwrap_or(defaults.feed),
            speed: float("speed")?.unwrap_or(defaults.speed),
            note: text("note").unwrap_or(defaults.note),
            cut_length: geometry("cut_length", defaults.cut_length),
            stick_out: geometry("stick_out", defaults.stick_out),
            inch: object.get("inch").and_then(Value::as_bool).unwrap_or(defaults.inch),
            feed_rev: geometry("feed_rev", defaults.feed_rev),
            feed_depth: geometry("feed_depth", defaults.feed_depth),
            feed_depth_rev: geometry("feed_depth_rev", defaults.feed_depth_rev),
            offset: ["offset_x", "offset_y", "offset_z"]
                .map(|key| float(key).ok().flatten().filter(|v| v.is_finite()).unwrap_or(0.0)),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ToolDatabase {
    pub path: PathBuf,
    pub backup_dir: Option<PathBuf>,
    pub tools: Vec<Tool>,
    pub problems: Vec<String>,
}

impl ToolDatabase {
    pub fn new(path: &Path, backup_dir: Option<&Path>) -> Self {
        Self {
            path: path.to_path_buf(),
            backup_dir: backup_dir.map(Path::to_path_buf),
            tools: Vec::new(),
            problems: Vec::new(),
        }
    }

    pub fn load(&mut self) -> &[Tool] {
        self.tools.clear();
        self.problems.clear();
        if !self.path.is_file() {
            return &self.tools;
        }
        let parsed = fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
        let data = match parsed {
            Ok(data) => data,
            Err(err) => {
                self.problems.push(format!("Werkzeugdatei nicht lesbar: {err}"));
                return &self.tools;
            }
        };
        let items = data.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
        for item in &items {
            match Tool::from_json(item) {
                Ok(tool) => self.tools.push(tool),
                Err(err) => self.problems.push(format!("Werkzeug übersprungen: {err}")),
            }
        }
        self.tools.sort_by_key(|t| t.number);
        &self.tools
    }

    /// Validate and save (backup of the previous file first).
    pub fn save(&mut self, tools: &[Tool], now: &DateTime<FixedOffset>) -> Result<(), ToolDataError> {
        let mut problems: Vec<String> = tools.iter().flat_map(Tool::problems).collect();
        let numbers: Vec<i64> = tools.iter().map(|t| t.number).collect();
        let mut duplicates: Vec<i64> =
            numbers.iter().copied().filter(|n| numbers.iter().filter(|m| *m == n).count() > 1).collect();
        duplicates.sort_unstable();
        duplicates.dedup();
        if !duplicates.is_empty() {
            let list: Vec<String> = duplicates.iter().map(|n| format!("T{n}")).collect();
            problems.push(format!("Doppelte Werkzeugnummern: {}", list.join(", ")));
        }
        if !problems.is_empty() {
            return Err(ToolDataError(problems.join("; ")));
        }
        if self.path.is_file() {
            if let Some(dir) = &self.backup_dir {
                backup_file(dir, &self.path, now)
                    .map_err(|e| ToolDataError(format!("Sicherung fehlgeschlagen: {e}")))?;
            }
        }
        let mut sorted = tools.to_vec();
        sorted.sort_by_key(|t| t.number);
        let payload = json!({"schema_version": 1, "tools": sorted.iter().map(Tool::to_json).collect::<Vec<_>>()});
        let text = serde_json::to_string_pretty(&payload).map_err(|e| ToolDataError(e.to_string()))?;
        atomic_write(&self.path, text.as_bytes(), true).map_err(|e| ToolDataError(e.to_string()))?;
        self.tools = sorted;
        Ok(())
    }

    pub fn get(&self, number: i64) -> Option<&Tool> {
        self.tools.iter().find(|t| t.number == number)
    }
}

/// User-defined text layout for a tool file (unverified for the DIALOG 11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolExportTemplate {
    pub header: String,
    pub line: String,
    pub footer: String,
}

impl ToolExportTemplate {
    pub fn configured(&self) -> bool {
        !self.line.trim().is_empty()
    }

    /// Layout of the tool file as observed in one output of a real FP2A on 2026-12-03
    /// (`%TT`, then `TT1 I/M:M R4 L160 S0 (3D Taster)`). The meaning of `I/M:M` and `S0` is
    /// unknown, they are kept literally. The end `?` and the checksum are appended when the
    /// file is created (see [`append_d11_end`]).
    pub fn observed_dialog11() -> Self {
        Self { header: "%TT".into(), line: "TT{T} I/M:M R{R} L{L} S0 ({NAME})".into(), footer: String::new() }
    }
}

/// Checksum of a DIALOG 11 file: 16-bit sum of all characters from the `%` of the
/// identification up to (not including) the `?` line, without CR, LF and spaces, written as
/// four hex digits. Confirmed on 26 files output by a real FP2A on 2026-12-03 (programs,
/// tool file, machine data) and on 69 machine data groups before.
pub fn d11_checksum(file: &[u8]) -> String {
    let sum = file
        .iter()
        .filter(|b| !matches!(**b, b'\r' | b'\n' | b' '))
        .fold(0u16, |acc, b| acc.wrapping_add(u16::from(*b)));
    format!("{sum:04X}")
}

/// Close a file with the end identification `?` and its checksum (CRLF line ends).
pub fn append_d11_end(file: &[u8]) -> Vec<u8> {
    let mut out = file.to_vec();
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.extend_from_slice(b"\r\n");
    }
    let checksum = d11_checksum(file);
    out.extend_from_slice(b"?\r\n");
    out.extend_from_slice(checksum.as_bytes());
    out.extend_from_slice(b"\r\n");
    out
}

/// Tool calls of a program that are missing in the tool table.
pub fn check_program_tools(used: &[String], tools: &[Tool]) -> Vec<String> {
    used.iter()
        .filter(|label| {
            let number = label.trim_start_matches('T').parse::<i64>().ok();
            !number.is_some_and(|n| tools.iter().any(|t| t.number == n))
        })
        .cloned()
        .collect()
}

/// Python `f"{value:.3f}".rstrip("0").rstrip(".")` with "-0" -> "0".
pub fn fmt_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" {
        "0".into()
    } else {
        text.to_string()
    }
}

/// Python `str.splitlines()` for template text ("\r\n" is one line break).
fn splitlines(text: &str) -> Vec<String> {
    const BREAKS: [char; 10] =
        ['\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}'];
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if BREAKS.contains(&c) {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Build a tool file from `template` (CR LF, 7-bit ASCII).
pub fn export_tool_file(tools: &[Tool], template: &ToolExportTemplate) -> Result<Vec<u8>, ToolDataError> {
    if !template.configured() {
        return Err(ToolDataError(
            "Keine Vorlage hinterlegt. Das Werkzeugdatei-Format der DIALOG 11 ist nicht bekannt - bitte zuerst eine \
             Werkzeugdatei von der Steuerung auslesen und danach die Vorlage einrichten."
                .into(),
        ));
    }
    if tools.is_empty() {
        return Err(ToolDataError("Werkzeugtabelle ist leer.".into()));
    }
    let mut lines: Vec<String> = Vec::new();
    if !template.header.trim().is_empty() {
        lines.extend(splitlines(&template.header));
    }
    let mut sorted = tools.to_vec();
    sorted.sort_by_key(|t| t.number);
    for tool in &sorted {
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
        lines.push(text);
    }
    if !template.footer.trim().is_empty() {
        lines.extend(splitlines(&template.footer));
    }
    let result = lines.join("\r\n") + "\r\n";
    if !result.is_ascii() {
        return Err(ToolDataError(
            "Die Werkzeugdatei enthält Zeichen außerhalb von 7-Bit-ASCII (z. B. Umlaute).".into(),
        ));
    }
    Ok(result.into_bytes())
}

/// Values of one tool read from a tool file of the control.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredTool {
    pub number: i64,
    pub length: Option<f64>,
    pub radius: Option<f64>,
    pub diameter: Option<f64>,
    /// Name from `{NAME}` (if the template has it and the line names one).
    pub name: Option<String>,
    /// Line in the file (1-based).
    pub line: usize,
}

/// Regular expression of a template line ("TT{T} L{L} R{R}" -> captures per placeholder).
fn template_regex(line: &str) -> Result<(regex::Regex, Vec<&'static str>), ToolDataError> {
    let mut pattern = String::from(r"^\s*");
    let mut order = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        let next = PLACEHOLDERS.iter().filter_map(|p| rest.find(p).map(|i| (i, *p))).min_by_key(|(i, _)| *i);
        let (literal, placeholder) = match next {
            Some((i, p)) => (rest.get(..i).unwrap_or_default(), Some(p)),
            None => (rest, None),
        };
        for (n, word) in literal.split_whitespace().enumerate() {
            if n > 0 || (literal.starts_with(char::is_whitespace) && !pattern.ends_with(r"\s*")) {
                pattern.push_str(r"\s+");
            }
            pattern.push_str(&regex::escape(word));
        }
        if literal.ends_with(char::is_whitespace) && !literal.trim().is_empty() {
            pattern.push_str(r"\s+");
        }
        let Some(placeholder) = placeholder else { break };
        let capture = match placeholder {
            "{T}" => r"(\d+)",
            "{NAME}" | "{TYP}" => r"(.*?)",
            _ => r"([+-]?(?:\d+(?:[.,]\d*)?|[.,]\d+))",
        };
        pattern.push_str(capture);
        order.push(placeholder);
        rest = rest.get(literal.len() + placeholder.len()..).unwrap_or_default();
    }
    pattern.push_str(r"\s*$");
    if !order.contains(&"{T}") {
        return Err(ToolDataError("Die Vorlagenzeile enthält kein {T} – Werkzeugnummern nicht erkennbar.".into()));
    }
    let regex = regex::Regex::new(&pattern).map_err(|e| ToolDataError(format!("Vorlage nicht auswertbar: {e}")))?;
    Ok((regex, order))
}

/// Read a tool file of the control with the configured template line (the format of the
/// DIALOG 11 is not known; the template must be set up from a real file of the control).
/// Lines that do not match the template are ignored.
pub fn parse_tool_file(data: &[u8], template: &ToolExportTemplate) -> Result<Vec<MeasuredTool>, ToolDataError> {
    if !template.configured() {
        return Err(ToolDataError(
            "Keine Vorlage hinterlegt – das Zeilenmuster der Werkzeugdatei wird zum Einlesen gebraucht.".into(),
        ));
    }
    let (regex, order) = template_regex(&template.line)?;
    let text = crate::library::decode_ascii(data);
    let number = |s: &str| s.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite());
    let mut out: Vec<MeasuredTool> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let Some(captures) = regex.captures(line) else { continue };
        let mut tool =
            MeasuredTool { number: 0, length: None, radius: None, diameter: None, name: None, line: index + 1 };
        for (placeholder, capture) in order.iter().zip(captures.iter().skip(1)) {
            let Some(value) = capture.map(|c| c.as_str()) else { continue };
            match *placeholder {
                "{T}" => tool.number = value.parse().unwrap_or(0),
                "{L}" => tool.length = number(value),
                "{R}" => tool.radius = number(value),
                "{D}" => tool.diameter = number(value),
                "{NAME}" => tool.name = Some(value.trim().to_string()).filter(|n| !n.is_empty()),
                _ => {}
            }
        }
        if tool.number > 0 {
            out.retain(|t| t.number != tool.number);
            out.push(tool);
        }
    }
    if out.is_empty() {
        return Err(ToolDataError("Keine Zeile der Datei passt zur Vorlagenzeile.".into()));
    }
    out.sort_by_key(|t| t.number);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_files_of_the_fp2a() {
        assert_eq!(d11_checksum(b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\n"), "0819");
        assert_eq!(d11_checksum(b"%10   ( -D11-000028- - - )\r\n"), "0388");
        assert_eq!(d11_checksum(b"%10*%   ( -D11-000028- - - )\r\nN10 G54\r\nN20 G0 X10\r\n"), "0716");
        assert_eq!(
            append_d11_end(b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)"),
            b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\n?\r\n0819\r\n"
        );
    }

    #[test]
    fn observed_dialog11_template_reads_received_tool_file() {
        let data = b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\nTT12 I/M:M R2.5 L98.25 S0 (Fraeser D5)\r\n?\r\n0819\r\n\x04\r\n";
        let tools = parse_tool_file(data, &ToolExportTemplate::observed_dialog11()).unwrap_or_default();
        let values: Vec<(i64, Option<f64>, Option<f64>)> =
            tools.iter().map(|t| (t.number, t.radius, t.length)).collect();
        assert_eq!(values, vec![(1, Some(4.0), Some(160.0)), (12, Some(2.5), Some(98.25))]);
    }

    #[test]
    fn repr_and_format_like_python() {
        for (value, text) in [
            (1500.0, "1500.0"),
            (0.5, "0.5"),
            (1e16, "1e+16"),
            (1.5e-5, "1.5e-05"),
            (-2.25, "-2.25"),
            (123456.789, "123456.789"),
        ] {
            assert_eq!(py_repr(value), text);
        }
        assert_eq!(fmt_number(5.0), "5");
        assert_eq!(fmt_number(-0.0001), "0");
        assert_eq!(fmt_number(2.5005), "2.501");
        assert_eq!(splitlines("a\r\nb\n\nc\n"), ["a", "b", "", "c"]);
    }

    #[test]
    fn save_validates_and_exports() {
        let root = std::env::temp_dir().join(format!("deckellink-tools-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let now = DateTime::parse_from_rfc3339("2026-11-28T10:00:00+01:00").unwrap();
        let mut db = ToolDatabase::new(&root.join(TOOL_FILE), Some(&root.join("backups")));
        let mut bad = Tool::new(0);
        bad.diameter = 1500.0;
        let err = db.save(&[bad, Tool::new(2), Tool::new(2)], &now).unwrap_err();
        assert_eq!(
            err.0,
            "T0: Werkzeugnummer muss zwischen 1 und 99999 liegen; T0: Durchmesser 1500.0 ist unplausibel; \
             Doppelte Werkzeugnummern: T2"
        );
        let mut t5 = Tool::new(5);
        t5.name = "VHM 8".into();
        t5.diameter = 8.0;
        db.save(&[t5, Tool::new(1)], &now).unwrap();
        db.save(&[Tool::new(1)], &now).unwrap();
        assert!(root.join("backups").read_dir().unwrap().count() == 1);
        let mut other = ToolDatabase::new(&root.join(TOOL_FILE), None);
        assert_eq!(other.load().len(), 1);
        let template =
            ToolExportTemplate { header: "%T\n".into(), line: "T{T} R{R} {NAME}".into(), footer: String::new() };
        let mut t5 = Tool::new(5);
        t5.name = "VHM".into();
        let data = export_tool_file(&[t5, Tool::new(1)], &template).unwrap();
        assert_eq!(data, b"%T\r\nT1 R5 \r\nT5 R5 VHM\r\n");
        assert_eq!(check_program_tools(&["T1".into(), "TT3".into()], &other.tools), ["TT3"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_file_is_read_with_the_template_line() {
        let template =
            ToolExportTemplate { header: "%TOOLS".into(), line: "TT{T}  L{L} R{R} ;{NAME}".into(), footer: "%".into() };
        let mut tool = Tool::new(11641);
        tool.length = 180.5;
        tool.diameter = 16.0;
        tool.name = "SCHRUPP".into();
        let data = export_tool_file(&[tool, Tool::new(7)], &template).unwrap();
        let read = parse_tool_file(&data, &template).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!((read[1].number, read[1].length, read[1].radius), (11641, Some(180.5), Some(8.0)));
        let other = b"TT 5 L 120,25 R4 ;X\r\nfoo\r\nTT5 L121 R4 ;Y\r\n";
        let read = parse_tool_file(other, &template).unwrap();
        assert_eq!((read.len(), read[0].length), (1, Some(121.0)));
        let no_t = ToolExportTemplate { line: "L{L}".into(), ..Default::default() };
        assert!(parse_tool_file(b"L1", &no_t).is_err());
        assert!(parse_tool_file(b"nichts", &template).is_err());
    }
}
