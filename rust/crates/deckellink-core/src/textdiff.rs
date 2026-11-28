//! Line comparison of two program versions (Myers' algorithm, shortest edit script).

/// Kind of a line in the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    Removed,
    Added,
}

/// One line of the comparison with its line numbers in the old and new text (1-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub change: Change,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

/// Largest number of differing lines that is compared in detail.
pub const MAX_EDITS: usize = 4000;

fn split(text: &str) -> Vec<&str> {
    text.lines().collect()
}

/// Compare two texts line by line. Line ends (CR LF / LF) are ignored. With more than
/// [`MAX_EDITS`] differences the result is `None`.
pub fn compare(old: &str, new: &str) -> Option<Comparison> {
    let a = split(old);
    let b = split(new);
    // common prefix and suffix are trivially equal
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a.iter().rev().zip(b.iter().rev()).take(max_suffix).take_while(|(x, y)| x == y).count();
    let a_mid = a.get(prefix..a.len() - suffix)?;
    let b_mid = b.get(prefix..b.len() - suffix)?;
    let script = myers(a_mid, b_mid)?;
    let mut lines = Vec::with_capacity(a.len().max(b.len()) + script.len());
    for (i, text) in a.iter().take(prefix).enumerate() {
        lines.push(DiffLine {
            change: Change::Same,
            old_line: Some(i + 1),
            new_line: Some(i + 1),
            text: (*text).into(),
        });
    }
    let (mut i, mut j) = (prefix, prefix);
    let (mut added, mut removed) = (0, 0);
    for change in script {
        match change {
            Change::Same => {
                let text = a.get(i).copied().unwrap_or_default();
                lines.push(DiffLine { change, old_line: Some(i + 1), new_line: Some(j + 1), text: text.into() });
                i += 1;
                j += 1;
            }
            Change::Removed => {
                let text = a.get(i).copied().unwrap_or_default();
                lines.push(DiffLine { change, old_line: Some(i + 1), new_line: None, text: text.into() });
                i += 1;
                removed += 1;
            }
            Change::Added => {
                let text = b.get(j).copied().unwrap_or_default();
                lines.push(DiffLine { change, old_line: None, new_line: Some(j + 1), text: text.into() });
                j += 1;
                added += 1;
            }
        }
    }
    for k in 0..suffix {
        let text = a.get(i + k).copied().unwrap_or_default();
        lines.push(DiffLine {
            change: Change::Same,
            old_line: Some(i + k + 1),
            new_line: Some(j + k + 1),
            text: text.into(),
        });
    }
    Some(Comparison { lines, added, removed })
}

/// Shortest edit script from `a` to `b`.
fn myers(a: &[&str], b: &[&str]) -> Option<Vec<Change>> {
    let n = isize::try_from(a.len()).ok()?;
    let m = isize::try_from(b.len()).ok()?;
    let max = usize::try_from(n + m).ok()?.min(MAX_EDITS);
    let offset = isize::try_from(max).ok()? + 1;
    let size = 2 * max + 3;
    let mut v = vec![0_isize; size];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let index = |k: isize| usize::try_from(k + offset).ok();
    let get = |v: &[isize], k: isize| index(k).and_then(|i| v.get(i).copied()).unwrap_or(0);
    let mut found = None;
    'outer: for d in 0..=isize::try_from(max).ok()? {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let mut x = if k == -d || (k != d && get(&v, k - 1) < get(&v, k + 1)) {
                get(&v, k + 1)
            } else {
                get(&v, k - 1) + 1
            };
            let mut y = x - k;
            while x < n && y < m {
                let same =
                    usize::try_from(x).ok().and_then(|i| a.get(i)) == usize::try_from(y).ok().and_then(|j| b.get(j));
                if !same {
                    break;
                }
                x += 1;
                y += 1;
            }
            if let Some(slot) = index(k).and_then(|i| v.get_mut(i)) {
                *slot = x;
            }
            if x >= n && y >= m {
                found = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }
    let d_end = found?;
    // backtrack
    let mut script = Vec::new();
    let (mut x, mut y) = (n, m);
    let mut d = d_end;
    while d > 0 {
        let v = trace.get(usize::try_from(d).ok()?)?;
        let k = x - y;
        let prev_k = if k == -d || (k != d && get(v, k - 1) < get(v, k + 1)) { k + 1 } else { k - 1 };
        let prev_x = get(v, prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            script.push(Change::Same);
            x -= 1;
            y -= 1;
        }
        script.push(if x == prev_x { Change::Added } else { Change::Removed });
        x = prev_x;
        y = prev_y;
        d -= 1;
    }
    while x > 0 && y > 0 {
        script.push(Change::Same);
        x -= 1;
        y -= 1;
    }
    script.reverse();
    Some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rebuild(c: &Comparison, side: Change) -> String {
        c.lines
            .iter()
            .filter(|l| l.change == Change::Same || l.change == side)
            .map(|l| format!("{}\n", l.text))
            .collect()
    }

    #[test]
    fn compare_programs() {
        let old = "N10 T3 M6\nN20 G0 X10\nN30 G1 Z-5 F100\nN40 M30\n";
        let new = "N10 T3 M6\nN20 G0 X12\nN30 G1 Z-5 F100\nN35 G1 X20\nN40 M30\n";
        let c = compare(old, new).unwrap();
        assert_eq!((c.added, c.removed), (2, 1));
        assert_eq!(rebuild(&c, Change::Removed), old);
        assert_eq!(rebuild(&c, Change::Added), new);
        let changed: Vec<_> = c.lines.iter().filter(|l| l.change != Change::Same).collect();
        assert_eq!(changed[0].old_line, Some(2));
        assert_eq!(changed[0].change, Change::Removed);
        assert_eq!(compare("a\r\nb\r\n", "a\nb\n").unwrap().added, 0);
        assert_eq!(compare("", "x\n").unwrap().added, 1);
        assert_eq!(compare("x\n", "").unwrap().removed, 1);
    }

    #[test]
    fn random_texts_round_trip() {
        let mut seed: u64 = 7;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            seed >> 33
        };
        for _ in 0..200 {
            let mut make = || (0..next() % 30).map(|_| format!("L{}\n", next() % 6)).collect::<String>();
            let (old, new) = (make(), make());
            let c = compare(&old, &new).unwrap();
            assert_eq!(rebuild(&c, Change::Removed), old);
            assert_eq!(rebuild(&c, Change::Added), new);
        }
    }
}
