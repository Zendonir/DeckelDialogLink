//! Names of the machine parameters (`M01009` → "Inkremente / Umlauf").
//!
//! Source: the parameter descriptors in the DIALOG 11 firmware 7.07 (static analysis of the
//! user's EPROMs; 4.274 only where 7.07 has no text). The assignment number → text was read
//! from the ROM tables, not checked parameter by parameter at the machine
//! (docs/VERIFICATION_CHECKLIST.md). The names only explain; they never change data or the
//! write gate.

use std::collections::HashMap;
use std::sync::OnceLock;

const TABLE: &str = include_str!("mp_names.tsv");

/// Name of one machine parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParameterName {
    /// Software version the text comes from (`7.07`, `4.274`).
    pub software: &'static str,
    pub german: &'static str,
    pub english: &'static str,
}

fn table() -> &'static HashMap<&'static str, ParameterName> {
    static NAMES: OnceLock<HashMap<&'static str, ParameterName>> = OnceLock::new();
    NAMES.get_or_init(|| {
        TABLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let number = parts.next()?;
                let software = parts.next()?;
                let german = parts.next()?;
                let english = parts.next().unwrap_or_default();
                Some((number, ParameterName { software, german, english }))
            })
            .collect()
    })
}

/// Name of parameter `number` (five digits, `01009`; also `M01009`), if known.
pub fn parameter_name(number: &str) -> Option<ParameterName> {
    let number = number.trim();
    let number = number.strip_prefix('M').unwrap_or(number);
    table().get(number).copied()
}

/// Number of known names.
pub fn known_names() -> usize {
    table().len()
}

/// Parameter number of a parameter line `M01009 2000`, also as diff line (`+M01009 …`).
pub fn line_number(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(['+', '-', ' ']).unwrap_or(line);
    let digits = rest.strip_prefix('M')?.get(..5)?;
    let after = rest.get(6..7).unwrap_or(" ");
    (digits.bytes().all(|b| b.is_ascii_digit()) && after.trim().is_empty()).then_some(digits)
}

/// `line` with the parameter name appended (`M01009 2000   « Inkremente / Umlauf »`); other
/// lines unchanged. Only for display, never for data that is sent or stored.
pub fn annotate(line: &str) -> String {
    match line_number(line).and_then(parameter_name) {
        Some(name) => format!("{line}   « {} »", name.german),
        None => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_for_parameter_lines() {
        assert!(known_names() > 900);
        let n = parameter_name("00001").map(|n| n.german);
        assert_eq!(n, Some("Maximalgeschwindigkeit Maschine"));
        assert_eq!(parameter_name("M65034").map(|n| n.german), Some("Maschinennummer"));
        assert_eq!(parameter_name("99999"), None);
        assert_eq!(line_number("M01009 2000"), Some("01009"));
        assert_eq!(line_number("+M01009 2000"), Some("01009"));
        assert_eq!(line_number("-M01009"), Some("01009"));
        assert_eq!(line_number("%MPG01 (ACHSE)"), None);
        assert_eq!(line_number("M010099 1"), None);
        assert!(annotate("+M01009 2000").ends_with("« Inkremente / Umlauf »"), "{}", annotate("+M01009 2000"));
        assert_eq!(annotate("?"), "?");
    }
}
