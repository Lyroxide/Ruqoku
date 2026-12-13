use std::fmt;

use super::Platform;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keystroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
    pub func: bool,
    pub key: String,
}

/// A key sequence: one or more key presses.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keys(Vec<Keystroke>);

/// Text that is not a key sequence.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not a key sequence")]
pub struct BadKeys(pub String);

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

    /// The sequence as a person reads it, the way the platform writes
    /// shortcuts in its menus: `Ctrl+Shift+P` elsewhere, `⇧⌘P` on macOS. Key
    /// presses are parted by a space.
    pub fn label(&self, platform: Platform) -> String {
        let sep = match platform {
            Platform::Mac => "",
            Platform::Other => "+",
        };
        self.0.iter().map(|k| k.caps(platform).join(sep)).collect::<Vec<_>>().join(" ")
    }

    /// Whether `other` is this sequence or its beginning.
    pub fn starts_with(&self, other: &Keys) -> bool {
        self.0.starts_with(&other.0)
    }
}

impl Keystroke {
    /// The keys pressed together, one name for each key cap, modifiers first
    /// in the platform's order: Ctrl, Alt, Shift and the logo key elsewhere,
    /// ⌃ ⌥ ⇧ ⌘ on macOS.
    pub fn caps(&self, platform: Platform) -> Vec<String> {
        let mac = platform == Platform::Mac;
        let logo = if cfg!(target_os = "windows") { "Win" } else { "Super" };
        let modifiers = if mac {
            [(self.func, "fn"), (self.ctrl, "⌃"), (self.alt, "⌥"), (self.shift, "⇧"), (self.cmd, "⌘")]
        } else {
            [(self.func, "Fn"), (self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.cmd, logo)]
        };
        let mut caps: Vec<String> = modifiers.iter().filter(|(on, _)| *on).map(|(_, name)| name.to_string()).collect();
        let key = match (self.key.as_str(), mac) {
            ("up", _) => "↑",
            ("down", _) => "↓",
            ("left", _) => "←",
            ("right", _) => "→",
            ("space", _) => "Space",
            ("escape", _) => "Esc",
            ("enter", true) => "↩",
            ("enter", false) => "Enter",
            ("tab", true) => "⇥",
            ("tab", false) => "Tab",
            ("backspace", true) => "⌫",
            ("backspace", false) => "Backspace",
            ("delete", true) => "⌦",
            ("delete", false) => "Delete",
            ("insert", _) => "Insert",
            ("home", _) => "Home",
            ("end", _) => "End",
            ("pageup", _) => "PgUp",
            ("pagedown", _) => "PgDn",
            (key, _) => {
                caps.push(key.to_uppercase());
                return caps;
            }
        };
        caps.push(key.to_string());
        caps
    }

    fn parse(source: &str, platform: Platform) -> Option<Keystroke> {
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
