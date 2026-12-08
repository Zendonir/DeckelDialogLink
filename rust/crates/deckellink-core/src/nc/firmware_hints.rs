//! Hints from the static analysis of the NC lexer in the firmware NPP 7.07 (done by the user,
//! not checked at the machine): numbers with more than 7 digits before or 6 after the point,
//! lowercase letters, `;`, `@` and tab characters outside of quoted or bracketed text are not
//! accepted by the lexer. Only hints: they never block a transfer and are not part of the
//! shared analysis (Python parity). Head (`%…`), `?`, checksum and EOT lines are skipped.

/// Most line numbers listed per hint.
const MAX_LINES: usize = 6;

struct Rule {
    text: &'static str,
    lines: Vec<usize>,
}

/// Hints for `data` (empty = nothing found).
pub fn firmware_hints(data: &[u8]) -> Vec<String> {
    let mut rules = [
        Rule { text: "Zahl mit mehr als 7 Vorkomma- oder 6 Nachkommastellen", lines: Vec::new() },
        Rule { text: "Kleinbuchstaben außerhalb von Klammern/Anführungszeichen", lines: Vec::new() },
        Rule { text: "Zeichen „;“ oder „@“", lines: Vec::new() },
        Rule { text: "Tabulator", lines: Vec::new() },
    ];
    let text = String::from_utf8_lossy(data);
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        let skip = trimmed.is_empty()
            || trimmed.starts_with('%')
            || trimmed == "?"
            || trimmed.starts_with('\u{4}')
            || (trimmed.len() == 4 && trimmed.chars().all(|c| c.is_ascii_hexdigit()));
        if skip {
            continue;
        }
        let code = outside_text(line);
        let found = [
            too_long_number(&code),
            code.chars().any(|c| c.is_ascii_lowercase()),
            code.contains([';', '@']),
            code.contains('\t'),
        ];
        for (rule, hit) in rules.iter_mut().zip(found) {
            if hit {
                rule.lines.push(index + 1);
            }
        }
    }
    rules
        .iter()
        .filter(|r| !r.lines.is_empty())
        .map(|r| {
            let shown: Vec<String> = r.lines.iter().take(MAX_LINES).map(ToString::to_string).collect();
            let more = r.lines.len().saturating_sub(MAX_LINES);
            let more = if more > 0 { format!(" (+{more} weitere)") } else { String::new() };
            format!("{} – Zeile {}{more}", r.text, shown.join(", "))
        })
        .collect()
}

/// The line without text in brackets or double quotes.
fn outside_text(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let (mut depth, mut quoted) = (0usize, false);
    for c in line.chars() {
        match c {
            '"' if depth == 0 => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth = depth.saturating_sub(1),
            _ if depth == 0 && !quoted => out.push(c),
            _ => {}
        }
    }
    out
}

fn too_long_number(code: &str) -> bool {
    let mut integer = 0usize;
    let mut decimals = 0usize;
    let mut after_point = false;
    for c in code.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            if after_point {
                decimals += 1;
            } else {
                integer += 1;
            }
        } else if c == '.' && !after_point {
            after_point = true;
        } else {
            if integer > 7 || decimals > 6 {
                return true;
            }
            integer = 0;
            decimals = 0;
            after_point = false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_from_the_firmware_lexer() {
        let clean = b"%10   ( -D11- Bohrplatte)\r\nN10 G1 X1234567.123456 F200\r\nT1 (fRAESER)\r\nN20 \"text; @ x\"\r\n?\r\n038E\r\n\x04";
        assert!(firmware_hints(clean).is_empty(), "{:?}", firmware_hints(clean));
        let bad = b"%10\r\nN10 G1 X12345678\r\nN20 x10\r\nN30 Y1.1234567\r\nN40 G0;\r\nN50\tG0\r\n";
        let hints = firmware_hints(bad);
        assert_eq!(hints.len(), 4, "{hints:?}");
        assert_eq!(hints[0], "Zahl mit mehr als 7 Vorkomma- oder 6 Nachkommastellen – Zeile 2, 4");
        assert!(hints[1].ends_with("Zeile 3"));
        assert!(hints[2].ends_with("Zeile 5") && hints[3].ends_with("Zeile 6"));
        let many: Vec<u8> = (0..10).flat_map(|_| b"n1\r\n".to_vec()).collect();
        assert!(firmware_hints(&many)[0].ends_with("(+4 weitere)"));
    }
}
