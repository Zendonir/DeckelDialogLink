//! File structure of the DIALOG 11 as output by the control (observed at a real FP2A on
//! 2026-12-03): every part starts with a head line `%<name>…` (e.g. `%10   ( -D11-000028- - - )`,
//! `%10*T …`, `%10*P …`, `%10*% …`) and ends with a line `?` followed by a line with the
//! checksum ([`crate::tooldb::d11_checksum`] over the part from `%` up to the `?` line).
//!
//! [`renumber`] changes the program name of every head line, e.g. `%10` → `%99`, and
//! recomputes the checksums. It works on a copy: the original file is never changed. It
//! refuses data whose checksums do not match, so it never "repairs" a damaged file.

use crate::tooldb::d11_checksum;

/// Program name of a head line: the text after `%` up to `*`, space, `(` or the line end.
pub fn head_name(line: &[u8]) -> Option<&[u8]> {
    let rest = line.strip_prefix(b"%")?;
    let end = rest.iter().position(|b| matches!(b, b'*' | b' ' | b'(' | b'\r' | b'\n')).unwrap_or(rest.len());
    rest.get(..end).filter(|name| !name.is_empty())
}

/// What the control writes into the head comment of a program, e.g.
/// `%10   ( -D11-0000D8-__E___-12.12.27-Bohrplatte)` (observed at the FP2A on 2026-12-04;
/// meaning of the flags field unknown).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeadInfo {
    /// Program name (`10`, macro `%1`, `TT`).
    pub name: String,
    /// Size field (hexadecimal in the head), if present.
    pub size: Option<u32>,
    /// Flags field as written (`__E___`), empty if none.
    pub flags: String,
    /// Date as written by the control (`12.12.27`), empty if none.
    pub date: String,
    /// Comment of the operator (`Bohrplatte`), empty if none.
    pub comment: String,
}

/// Head information of a main head line (`%10 …`, `%%1 …`, not `%10*T`); `None` otherwise.
pub fn head_info(line: &[u8]) -> Option<HeadInfo> {
    let line = String::from_utf8_lossy(line);
    let line = line.trim_end();
    let name = String::from_utf8_lossy(head_name(line.as_bytes())?).into_owned();
    let after = line.get(1 + name.len()..).unwrap_or_default();
    if after.starts_with('*') {
        return None;
    }
    let mut info = HeadInfo { name, ..HeadInfo::default() };
    let (Some(open), Some(close)) = (after.find('('), after.rfind(')')) else { return Some(info) };
    let inner = after.get(open + 1..close).unwrap_or_default();
    let parts: Vec<&str> = inner.splitn(6, '-').collect();
    match parts.as_slice() {
        [_, _, size, flags, date, comment] => {
            info.size = u32::from_str_radix(size.trim(), 16).ok();
            info.flags = flags.trim().to_string();
            info.date = date.trim().to_string();
            info.comment = comment.trim().to_string();
        }
        _ => info.comment = inner.trim().to_string(),
    }
    Some(info)
}

/// Head information of every main head in `data` (file or directory of the control).
pub fn head_infos(data: &[u8]) -> Vec<HeadInfo> {
    lines(data).iter().filter_map(|l| head_info(l)).collect()
}

/// Program name requested by the CNC in `TDPP`/`RDPP`: the identification without spaces
/// and without the leading `%` (`  %99` → `99`).
pub fn requested_name(ident: &str) -> Option<String> {
    let name = ident.trim().strip_prefix('%')?.trim();
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| name.to_string())
}

/// Lines with their line end.
fn lines(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|b| *b == b'\n').collect()
}

fn trimmed(line: &[u8]) -> &[u8] {
    let end = line.iter().rposition(|b| !matches!(b, b'\r' | b'\n' | b' ')).map_or(0, |i| i + 1);
    line.get(..end).unwrap_or_default()
}

/// Names of all head lines in order.
pub fn program_names(data: &[u8]) -> Vec<String> {
    lines(data).iter().filter_map(|l| head_name(l)).map(|n| String::from_utf8_lossy(n).into_owned()).collect()
}

/// Result of [`complete_checksums`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completed {
    pub data: Vec<u8>,
    /// What was added or recomputed, one German line per part (empty = file was complete).
    pub notes: Vec<String>,
    /// Checksums that were given but did not match (the file was changed after the output of
    /// the control or is damaged): shown to the operator before sending.
    pub mismatched: usize,
}

fn is_checksum(line: &[u8]) -> bool {
    let t = trimmed(line);
    t.len() == 4 && t.iter().all(u8::is_ascii_hexdigit)
}

/// Close every part of a DIALOG 11 file with `?` and the checksum the control computes
/// (observed: sum over the part from `%` to before `?` without CR, LF and spaces). Missing
/// `?`/checksum lines are added, wrong checksums (e.g. `0000` written by hand) replaced. Works
/// on a copy; data without head lines is returned unchanged.
pub fn complete_checksums(data: &[u8]) -> Completed {
    let all = lines(data);
    if !all.iter().any(|l| head_name(l).is_some()) {
        return Completed { data: data.to_vec(), ..Completed::default() };
    }
    let eol: &[u8] = if data.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let mut done = Completed { data: Vec::with_capacity(data.len() + 16), ..Completed::default() };
    // open part: (head label, bytes for the checksum)
    let mut part: Option<(String, Vec<u8>)> = None;
    let mut expect: Option<(String, String)> = None; // (label, computed) after a `?` line
    let close = |out: &mut Completed, label: &str, body: &[u8]| {
        let sum = d11_checksum(body);
        out.data.extend_from_slice(b"?");
        out.data.extend_from_slice(eol);
        out.data.extend_from_slice(sum.as_bytes());
        out.data.extend_from_slice(eol);
        out.notes.push(format!("{label}: „?“ und Prüfsumme {sum} ergänzt"));
    };
    for line in all {
        if let Some((label, computed)) = expect.take() {
            if is_checksum(line) {
                let given = String::from_utf8_lossy(trimmed(line)).to_uppercase();
                if given != computed {
                    if given != "0000" {
                        done.mismatched += 1;
                    }
                    done.notes.push(format!("{label}: Prüfsumme {given} → {computed}"));
                }
                done.data.extend_from_slice(computed.as_bytes());
                done.data.extend_from_slice(line.get(trimmed(line).len()..).unwrap_or_default());
                continue;
            }
            done.data.extend_from_slice(computed.as_bytes());
            done.data.extend_from_slice(eol);
            done.notes.push(format!("{label}: Prüfsumme {computed} ergänzt"));
        }
        let end_of_part = head_name(line).is_some() || trimmed(line).starts_with(b"\x04");
        if end_of_part {
            if let Some((label, body)) = part.take() {
                close(&mut done, &label, &body);
            }
        }
        if head_name(line).is_some() {
            let label = String::from_utf8_lossy(trimmed(line)).split(' ').next().unwrap_or_default().to_string();
            part = Some((label, line.to_vec()));
            done.data.extend_from_slice(line);
            continue;
        }
        if trimmed(line) == b"?" {
            if let Some((label, body)) = part.take() {
                expect = Some((label, d11_checksum(&body)));
            }
            done.data.extend_from_slice(line);
            if !line.ends_with(b"\n") {
                done.data.extend_from_slice(eol);
            }
            continue;
        }
        if let Some((_, body)) = part.as_mut() {
            body.extend_from_slice(line);
        }
        done.data.extend_from_slice(line);
    }
    if let Some((label, computed)) = expect.take() {
        done.data.extend_from_slice(computed.as_bytes());
        done.data.extend_from_slice(eol);
        done.notes.push(format!("{label}: Prüfsumme {computed} ergänzt"));
    }
    if let Some((label, body)) = part.take() {
        if !done.data.ends_with(b"\n") {
            done.data.extend_from_slice(eol);
        }
        close(&mut done, &label, &body);
    }
    done
}

/// Result of [`renumber`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renumbered {
    pub data: Vec<u8>,
    pub from: String,
    pub to: String,
    /// Number of head lines changed (= checksums recomputed).
    pub parts: usize,
}

/// Change the program name `from` in all head lines to `to` and recompute the checksum of each
/// part. Errors (German) when the data has no head line with `from`, a part has no `?` /
/// checksum line, or a checksum of the original does not match.
pub fn renumber(data: &[u8], from: &str, to: &str) -> Result<Renumbered, String> {
    if from == to {
        return Ok(Renumbered { data: data.to_vec(), from: from.into(), to: to.into(), parts: 0 });
    }
    let all = lines(data);
    let mut out: Vec<u8> = Vec::with_capacity(data.len() + 8);
    let mut part: Option<(Vec<u8>, Vec<u8>)> = None; // (original part, new part)
    let mut parts = 0usize;
    let mut expect_checksum = false;
    for line in all {
        if expect_checksum {
            expect_checksum = false;
            let Some((old_part, new_part)) = part.take() else { continue };
            let given = String::from_utf8_lossy(trimmed(line)).to_uppercase();
            let computed = d11_checksum(&old_part);
            if given != computed {
                return Err(format!(
                    "Prüfsumme der Originaldatei stimmt nicht (Datei {given}, berechnet {computed}) – Datei wird nicht geändert."
                ));
            }
            out.extend_from_slice(d11_checksum(&new_part).as_bytes());
            out.extend_from_slice(line.get(trimmed(line).len()..).unwrap_or_default());
            continue;
        }
        if let Some(name) = head_name(line) {
            if part.is_some() {
                return Err("Teil ohne Abschluss „?“ und Prüfsumme – Datei wird nicht geändert.".into());
            }
            if name == from.as_bytes() {
                let mut new_line = b"%".to_vec();
                new_line.extend_from_slice(to.as_bytes());
                new_line.extend_from_slice(line.get(1 + name.len()..).unwrap_or_default());
                part = Some((line.to_vec(), new_line.clone()));
                out.extend_from_slice(&new_line);
                parts += 1;
                continue;
            }
        }
        if trimmed(line) == b"?" {
            if part.is_some() {
                expect_checksum = true;
            }
            out.extend_from_slice(line);
            continue;
        }
        if let Some((old_part, new_part)) = part.as_mut() {
            old_part.extend_from_slice(line);
            new_part.extend_from_slice(line);
        }
        out.extend_from_slice(line);
    }
    if part.is_some() || expect_checksum {
        return Err("Teil ohne Abschluss „?“ und Prüfsumme – Datei wird nicht geändert.".into());
    }
    if parts == 0 {
        return Err(format!("Kein Programmkopf %{from} in der Datei."));
    }
    Ok(Renumbered { data: out, from: from.into(), to: to.into(), parts })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Program 10 in the structure output by the FP2A on 2026-12-03 (block lines shortened).
    const P10: &[u8] = b"\r\n\r\n%10   ( -D11-000028- - - )\r\n?\r\n0388\r\n\r\n%10*T   ( - -000000- - - )\r\n?\r\n0356\r\n\r\n\
%10*P   ( - -000000- - - )\r\n?\r\n0352\r\n\r\n%10*%   ( -D11-000028- - - )\r\nN10 G54\r\nN20 G0 X10\r\n?\r\n0716\r\n\x04";

    #[test]
    fn checksums_are_completed_like_the_control_writes_them() {
        // complete file of the control: unchanged
        let ok = complete_checksums(P10);
        assert_eq!(ok.data, P10);
        assert!(ok.notes.is_empty());
        // `0000` written by hand and a part without `?`: completed, no mismatch warning
        let hand =
            b"%10   ( -D11-000028- - - )\r\n?\r\n0000\r\n\r\n%10*%   ( -D11-000028- - - )\r\nN10 G54\r\nN20 G0 X10\r\n";
        let done = complete_checksums(hand);
        assert_eq!(done.mismatched, 0);
        assert_eq!(done.notes.len(), 2, "{:?}", done.notes);
        let again = complete_checksums(&done.data);
        assert!(again.notes.is_empty(), "{:?} {}", again.notes, String::from_utf8_lossy(&done.data));
        assert!(done.data.ends_with(b"N20 G0 X10\r\n?\r\n0716\r\n"), "{}", String::from_utf8_lossy(&done.data));
        // a wrong, non-zero checksum is replaced and reported
        let wrong = String::from_utf8_lossy(P10).replace("0716", "0717");
        let fixed = complete_checksums(wrong.as_bytes());
        assert_eq!(fixed.mismatched, 1);
        assert_eq!(fixed.data, P10);
        // `?` without a checksum line, file end with EOT
        let no_sum = complete_checksums(b"%10   ( - )\r\nN10 G0\r\n?\r\n\x04");
        assert_eq!(no_sum.notes.len(), 1);
        assert!(complete_checksums(&no_sum.data).notes.is_empty());
        // no D11 heads: untouched
        assert_eq!(complete_checksums(b"N10 G0\r\n").data, b"N10 G0\r\n");
    }

    #[test]
    fn names() {
        assert_eq!(head_name(b"%10*T   ( - )\r\n"), Some(&b"10"[..]));
        assert_eq!(head_name(b"%TT\r\n"), Some(&b"TT"[..]));
        assert_eq!(head_name(b"N10\r\n"), None);
        assert_eq!(requested_name("  %99"), Some("99".into()));
        assert_eq!(requested_name("  %MPG?"), None);
        assert_eq!(program_names(P10), vec!["10", "10", "10", "10"]);
    }

    #[test]
    fn renumber_keeps_structure_and_recomputes_checksums() {
        let r = renumber(P10, "10", "99").unwrap();
        assert_eq!(r.parts, 4);
        assert_eq!(program_names(&r.data), vec!["99", "99", "99", "99"]);
        // every part checks against its new checksum, the rest is unchanged
        let text = String::from_utf8_lossy(&r.data).into_owned();
        assert!(text.starts_with("\r\n\r\n%99   ( -D11-000028- - - )\r\n?\r\n"));
        assert!(r.data.ends_with(b"\r\n\x04"));
        let sum = |s: &str| d11_checksum(s.as_bytes());
        assert_eq!(sum("%99   ( -D11-000028- - - )\r\n"), text.lines().nth(4).unwrap());
        assert_eq!(sum("%99*%   ( -D11-000028- - - )\r\nN10 G54\r\nN20 G0 X10\r\n"), text.lines().nth(18).unwrap());
        // back again gives the original bytes
        assert_eq!(renumber(&r.data, "99", "10").unwrap().data, P10);
    }

    #[test]
    fn refuses_damaged_or_foreign_data() {
        let mut bad = P10.to_vec();
        let at = bad.windows(4).position(|w| w == b"0388").unwrap();
        bad[at] = b'1';
        assert!(renumber(&bad, "10", "99").unwrap_err().contains("Prüfsumme"));
        assert!(renumber(P10, "11", "99").unwrap_err().contains("Kein Programmkopf"));
        assert!(renumber(b"%10\r\nN10\r\n", "10", "99").is_err());
        assert_eq!(renumber(P10, "10", "10").unwrap().data, P10);
    }

    #[test]
    fn head_comments_are_read() {
        let info = head_info(b"%10   ( -D11-0000D8-__E___-12.12.27-Bohrplatte)\r\n").unwrap();
        assert_eq!(info.name, "10");
        assert_eq!(info.size, Some(0xD8));
        assert_eq!(info.flags, "__E___");
        assert_eq!(info.date, "12.12.27");
        assert_eq!(info.comment, "Bohrplatte");
        let macro_head = head_info(b"%%1   ( -D11-000050-____F_-10.10.27-MAKRO BOHREN-2)").unwrap();
        assert_eq!((macro_head.name.as_str(), macro_head.comment.as_str()), ("%1", "MAKRO BOHREN-2"));
        let plain = head_info(b"%20   ( -D11-000028- - - )").unwrap();
        assert_eq!((plain.comment.as_str(), plain.date.as_str()), ("", ""));
        assert!(head_info(b"%10*T   ( - -000080- - - )").is_none());
        assert_eq!(head_info(b"%PP").unwrap().comment, "");
        let dir = b"%10   ( -D11-0000D8-__E___-12.12.27-Bohrplatte)\r\n%10*1   ( - -000018- - - )\r\n%20\r\n";
        assert_eq!(head_infos(dir).iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["10", "20"]);
    }
}
