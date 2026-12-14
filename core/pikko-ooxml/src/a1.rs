//! A1 cell names and the small formula rewrites the sheet code needs.

/// "B3" gives (row 2, col 1), both 0-based.
pub fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let mut col: u64 = 0;
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() && b[i].is_ascii_alphabetic() {
        col = col * 26 + (b[i].to_ascii_uppercase() - b'A' + 1) as u64;
        i += 1;
        if i > 3 {
            return None;
        }
    }
    if i == 0 || i == b.len() {
        return None;
    }
    let digits = &s[i..];
    if !digits.bytes().all(|c| c.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    let row: u64 = digits.parse().ok()?;
    if row == 0 || row > 1_048_576 || col == 0 || col > 16_384 {
        return None;
    }
    Some(((row - 1) as u32, (col - 1) as u32))
}

pub fn col_name(mut col: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

pub fn cell_name(row: u32, col: u32) -> String {
    format!("{}{}", col_name(col), row + 1)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

/// Calls `f(kind, text)` for each piece of a formula: kind `'s'` for string literals and quoted
/// names (text includes the quotes), `'w'` for a run of word characters, `'o'` for anything else.
fn pieces(formula: &str) -> Vec<(char, String)> {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < chars.len() {
                if chars[j] == c {
                    if chars.get(j + 1) == Some(&c) {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            out.push(('s', chars[i..j.min(chars.len())].iter().collect()));
            i = j;
        } else if is_word(c) || c == '$' {
            let mut j = i;
            while j < chars.len() && (is_word(chars[j]) || chars[j] == '$') {
                j += 1;
            }
            out.push(('w', chars[i..j].iter().collect()));
            i = j;
        } else {
            out.push(('o', c.to_string()));
            i += 1;
        }
    }
    out
}

fn split_ref(w: &str) -> Option<(bool, u32, bool, u32)> {
    // $A$1 style: (col_abs, col, row_abs, row)
    let (col_abs, rest) = match w.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, w),
    };
    let letters: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let rest = &rest[letters.len()..];
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (_, col) = parse_cell(&format!("{letters}1"))?;
    let row: u32 = digits.parse().ok()?;
    if row == 0 {
        return None;
    }
    Some((col_abs, col, row_abs, row - 1))
}

/// Move the relative references of a formula by (rows, cols), as when a formula is copied.
pub fn shift_formula(formula: &str, drow: i64, dcol: i64) -> String {
    let ps = pieces(formula);
    let mut out = String::new();
    for (i, (k, t)) in ps.iter().enumerate() {
        if *k != 'w' {
            out.push_str(t);
            continue;
        }
        let next_is_paren = ps.get(i + 1).is_some_and(|(_, n)| n == "(");
        let prev_is_word = false;
        match split_ref(t) {
            Some((ca, c, ra, r)) if !next_is_paren && !prev_is_word => {
                let nc = if ca { c as i64 } else { c as i64 + dcol };
                let nr = if ra { r as i64 } else { r as i64 + drow };
                if nc < 0 || nr < 0 || nc >= 16_384 || nr >= 1_048_576 {
                    out.push_str("#REF!");
                } else {
                    if ca {
                        out.push('$');
                    }
                    out.push_str(&col_name(nc as u32));
                    if ra {
                        out.push('$');
                    }
                    out.push_str(&(nr + 1).to_string());
                }
            }
            _ => out.push_str(t),
        }
    }
    out
}

/// A sheet name as a formula writes it: quoted when it has anything but letters, digits and `_`.
pub fn quote_sheet(name: &str) -> String {
    let plain = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
        && split_ref(name).is_none();
    if plain {
        name.to_string()
    } else {
        format!("'{}'", name.replace('\'', "''"))
    }
}

/// Rewrite `Old!A1` and `'Old'!A1` to the new name, leaving text strings alone.
pub fn rename_sheet_in_formula(formula: &str, from: &str, to: &str) -> String {
    let ps = pieces(formula);
    let mut out = String::new();
    for (i, (k, t)) in ps.iter().enumerate() {
        let bang = ps.get(i + 1).is_some_and(|(_, n)| n == "!");
        if bang && *k == 's' && t.starts_with('\'') {
            let inner = t[1..t.len().saturating_sub(1)].replace("''", "'");
            if inner.eq_ignore_ascii_case(from) {
                out.push_str(&quote_sheet(to));
                continue;
            }
        } else if bang && *k == 'w' && t.eq_ignore_ascii_case(from) {
            out.push_str(&quote_sheet(to));
            continue;
        }
        out.push_str(t);
    }
    out
}
