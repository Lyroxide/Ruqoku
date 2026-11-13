//! Key sequences in the framework's keystroke syntax, such as
//! `secondary-shift-z` or `ctrl-k ctrl-s`.

use std::fmt;

use super::Platform;

/// One key press with its modifiers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keystroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd on macOS; the Windows or Super key elsewhere.
    pub cmd: bool,
    pub func: bool,
    /// A single character, lower case for letters, or a named key.
    pub key: String,
}

/// A key sequence: one or more key presses.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keys(Vec<Keystroke>);

/// Text that is not a key sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadKeys(pub String);

impl fmt::Display for BadKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not a key sequence", self.0)
    }
}

/// Keys with a name, beside single characters.
const NAMED: [&str; 15] = [
    "backspace",
    "delete",
    "insert",
    "enter",
    "tab",
    "space",
    "escape",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .filter(|n| !n.starts_with('0'))
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=35).contains(&n))
}

impl Keys {
    /// Parses the framework's syntax: key presses separated by spaces, each
    /// `ctrl-`, `alt-`, `shift-`, `cmd-` and `fn-` in any order before a
    /// key. `secondary-` is Cmd on macOS and Ctrl elsewhere (§16.1). `cmd`
    /// may also be written `super` or `win`, and an upper-case letter means
    /// Shift with it. Unlike the framework, unknown key names are refused, so
    /// a mistyped key is reported rather than never matching.
    pub fn parse(source: &str, platform: Platform) -> Result<Keys, BadKeys> {
        let bad = || BadKeys(source.to_string());
        let strokes: Vec<Keystroke> =
            source.split_whitespace().map(|s| Keystroke::parse(s, platform)).collect::<Option<_>>().ok_or_else(bad)?;
        if strokes.is_empty() {
            return Err(bad());
        }
        Ok(Keys(strokes))
    }

    pub fn strokes(&self) -> &[Keystroke] {
        &self.0
    }

    /// Whether `other` is this sequence or its beginning.
    pub fn starts_with(&self, other: &Keys) -> bool {
        self.0.starts_with(&other.0)
    }
}

impl Keystroke {
    fn parse(source: &str, platform: Platform) -> Option<Keystroke> {
        // A trailing `-` after a separator is the minus key itself.
        let (modifiers, key) = match source.strip_suffix("--") {
            Some(m) => (m, "-"),
            None if source == "-" => ("", "-"),
            None => source.rsplit_once('-').unwrap_or(("", source)),
        };
        let mut k = Keystroke { ctrl: false, alt: false, shift: false, cmd: false, func: false, key: String::new() };
        for m in modifiers.split('-').filter(|_| !modifiers.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" => k.ctrl = true,
                "alt" => k.alt = true,
                "shift" => k.shift = true,
                "fn" => k.func = true,
                "cmd" | "super" | "win" => k.cmd = true,
                "secondary" => match platform {
                    Platform::Mac => k.cmd = true,
                    Platform::Other => k.ctrl = true,
                },
                _ => return None,
            }
        }
        let mut chars = key.chars();
        k.key = match (chars.next(), chars.next()) {
            (None, _) => return None,
            (Some(c), None) if c.is_ascii_uppercase() => {
                k.shift = true;
                c.to_ascii_lowercase().to_string()
            }
            (Some(c), None) if c.is_whitespace() => return None,
            (Some(c), None) => c.to_string(),
            _ => {
                let name = key.to_ascii_lowercase();
                if !NAMED.contains(&name.as_str()) && !is_function_key(&name) {
                    return None;
                }
                name
            }
        };
        Some(k)
    }
}

impl fmt::Display for Keystroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in
            [(self.ctrl, "ctrl-"), (self.alt, "alt-"), (self.shift, "shift-"), (self.func, "fn-"), (self.cmd, "cmd-")]
        {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// The framework's syntax with every modifier spelled out, so `secondary-`
/// never appears.
impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, k) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{k}")?;
        }
        Ok(())
    }
}
