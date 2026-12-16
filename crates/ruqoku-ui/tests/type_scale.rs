//! The interface takes every text size from `ruqoku_editor::scale`, so a
//! label reads the same wherever it sits and none falls under its floor.
//! This reads the sources of the two crates that draw the chrome and fails
//! on a size set any other way: gpui's own steps, which follow the rem and
//! include sizes under the floor, a button or an icon in the extra-small
//! class, or a size in pixels written out where it's used.

use std::fs;
use std::path::{Path, PathBuf};

/// Sizes that aren't the interface's: a picture of a page, a web page's
/// own text and the start screen's display title. Each is a file and the
/// text of its line.
const ALLOWED: &[(&str, &str)] = &[
    ("settings_page/presets.rs", ".text_size(px(14.0))"),
    ("web_view.rs", ".text_size(px(size))"),
    ("start.rs", ".text_size(px(56.))"),
];

const BANNED: &[&str] = &[
    ".text_xs()",
    ".text_sm()",
    ".text_base()",
    ".text_lg()",
    ".text_xl()",
    ".text_2xl()",
    ".text_3xl()",
    ".xsmall()",
    ".text_size(px(",
    ".text_size(rems(",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_chrome_sets_text_only_from_the_scale() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["ruqoku-ui", "ruqoku-editor"] {
        sources(&crates.join(name).join("src"), &mut files);
    }
    assert!(files.len() > 40, "found only {} sources", files.len());
    let mut found = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        let rel = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for banned in BANNED {
                if !code.contains(banned) {
                    continue;
                }
                let allowed = ALLOWED.iter().any(|(f, l)| rel.ends_with(f) && code.contains(l));
                if !allowed {
                    found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
                }
            }
        }
    }
    assert!(found.is_empty(), "sizes off the scale (use ruqoku_editor::scale):\n{}", found.join("\n"));
}

/// A label sits on the line `widgets::button` gives it, so the chrome makes
/// no button another way.
#[test]
fn the_chrome_makes_buttons_that_centre_their_labels() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["ruqoku-ui", "ruqoku-editor"] {
        sources(&crates.join(name).join("src"), &mut files);
    }
    let mut found = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        let rel = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let own = rel.ends_with("ruqoku-ui/src/widgets.rs") && code.contains("Button::new(id).line_height(");
            // GPUI's own PromptButton::new is a prompt's answer, not a button.
            let made = code.match_indices("Button::new(").any(|(at, _)| {
                !code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            });
            if made && !own {
                found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "buttons made without widgets::button:\n{}", found.join("\n"));
}

/// Every tooltip takes the interface's font and centred line metrics from
/// `widgets::tooltip` / `widgets::tooltip_element`, so the chrome never calls
/// GPUI Kit's `Tooltip::new` / `Tooltip::element` or `Button::tooltip` directly.
#[test]
fn the_chrome_makes_tooltips_that_use_the_interface_font_and_centre() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["ruqoku-ui", "ruqoku-editor"] {
        sources(&crates.join(name).join("src"), &mut files);
    }
    let mut found = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        let rel = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let in_widgets = rel.ends_with("ruqoku-ui/src/widgets.rs");
            if (code.contains("Tooltip::new(") || code.contains("Tooltip::element(")) && !in_widgets {
                found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
            if code.contains(".tooltip(") {
                let via_helper = code.contains("widgets::tooltip(") || (in_widgets && code.contains("tooltip(tip"));
                if !code.contains('|') || !via_helper {
                    found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
                }
            }
        }
    }
    assert!(found.is_empty(), "tooltips made without widgets::tooltip / widgets::tip:\n{}", found.join("\n"));
}
