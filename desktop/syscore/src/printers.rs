//! Printers and ink from fixed program output (`lpstat`, `ipptool`, `ippfind`),
//! and the fixed `lpadmin` argument lists. Nothing here runs a program.
use crate::text::clean_label;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrinterState {
    Idle,
    Printing,
    Offline,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printer {
    pub name: String,
    pub state: PrinterState,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ink {
    pub name: String,
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPrinter {
    pub uri: String,
    pub name: String,
}

const MAX_FOUND: usize = 50;

/// `lpstat -p` and `lpstat -d`. A line `printer NAME ...` starts a queue; the
/// indented lines after it give the reason. "disabled" is Offline when the
/// reason says the printer cannot be reached, otherwise Disabled (paused).
pub fn parse_lpstat(p_output: &str, d_output: &str) -> Vec<Printer> {
    let default = d_output
        .lines()
        .find_map(|l| l.split_once("system default destination:"))
        .map(|(_, n)| n.trim().to_string());
    // (name, first line rest, reason lines)
    let mut raw: Vec<(String, String, String)> = Vec::new();
    for line in p_output.lines() {
        if let Some(rest) = line.strip_prefix("printer ") {
            let (name, tail) = rest.split_once(' ').unwrap_or((rest, ""));
            raw.push((name.to_string(), tail.to_string(), String::new()));
        } else if line.starts_with(char::is_whitespace)
            && let Some(last) = raw.last_mut()
        {
            last.2.push_str(&line.to_lowercase());
            last.2.push('\n');
        }
    }
    raw.into_iter()
        .map(|(name, tail, reason)| {
            let state = if tail.starts_with("disabled") {
                let r = reason.as_str();
                if r.contains("waiting for printer")
                    || r.contains("offline")
                    || r.contains("not connected")
                    || r.contains("unable to connect")
                    || r.contains("cannot be reached")
                {
                    PrinterState::Offline
                } else {
                    PrinterState::Disabled
                }
            } else if tail.starts_with("now printing") {
                PrinterState::Printing
            } else {
                PrinterState::Idle
            };
            let is_default = default.as_deref() == Some(name.as_str());
            Printer {
                name: clean_label(&name, 60),
                state,
                is_default,
            }
        })
        .collect()
}

fn attr_list<'a>(out: &'a str, key: &str) -> Option<Vec<&'a str>> {
    out.lines().find_map(|l| {
        let t = l.trim_start();
        let rest = t.strip_prefix(key)?;
        if !rest.starts_with(' ') {
            return None;
        }
        let (_, v) = rest.split_once(" = ")?;
        Some(v.split(',').collect())
    })
}

/// Ink from `ipptool -tv ... get-printer-attributes.test`. Levels of -1, -2
/// and -3 (unknown) and anything unparseable are dropped; levels above 100
/// show as 100.
pub fn parse_ink(ipptool_output: &str) -> Vec<Ink> {
    let (Some(names), Some(levels)) = (
        attr_list(ipptool_output, "marker-names"),
        attr_list(ipptool_output, "marker-levels"),
    ) else {
        return Vec::new();
    };
    names
        .iter()
        .zip(levels.iter())
        .filter_map(|(n, l)| {
            let v: i64 = l.trim().parse().ok()?;
            if v < 0 {
                return None;
            }
            Some(Ink {
                name: clean_label(n.trim(), 60),
                percent: v.min(100) as u8,
            })
        })
        .collect()
}

pub fn is_low(i: &Ink) -> bool {
    i.percent <= 15
}

/// Output of `ippfind -T <s> _ipp._tcp _ipps._tcp --print-name --print`: for
/// each service a name line, then its URI line. Only `ipp:` and `ipps:` URIs
/// are kept, at most 50. A URI line that does not follow a name line is ignored.
pub fn parse_ippfind(out: &str) -> Vec<FoundPrinter> {
    let mut found = Vec::new();
    let mut lines = out.lines().map(str::trim).filter(|l| !l.is_empty());
    while let Some(name) = lines.next() {
        let Some(uri) = lines.next() else { break };
        if !(uri.starts_with("ipp://") || uri.starts_with("ipps://"))
            || uri.chars().any(char::is_control)
        {
            continue;
        }
        found.push(FoundPrinter {
            uri: uri.to_string(),
            name: clean_label(name, 60),
        });
        if found.len() == MAX_FOUND {
            break;
        }
    }
    found
}

fn valid_name(name: &str) -> Result<(), String> {
    let ok = (1..=127).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !name.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err("printer name not allowed".into())
    }
}

pub fn lpadmin_args_default_a4(name: &str) -> Result<Vec<String>, String> {
    valid_name(name)?;
    Ok(["-p", name, "-o", "media=iso_a4_210x297mm"]
        .map(String::from)
        .to_vec())
}

pub fn lpadmin_args_everywhere(name: &str, device_uri: &str) -> Result<Vec<String>, String> {
    valid_name(name)?;
    if !(device_uri.starts_with("ipp://") || device_uri.starts_with("ipps://"))
        || device_uri.chars().any(|c| c.is_control() || c == ' ')
    {
        return Err("only ipp and ipps addresses are allowed".into());
    }
    Ok(["-p", name, "-E", "-v", device_uri, "-m", "everywhere"]
        .map(String::from)
        .to_vec())
}
