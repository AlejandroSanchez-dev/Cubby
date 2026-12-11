//! Terminal output: structure and colour.
//!
//! Colours are the terminal's *named* ANSI colours (green, yellow...), never
//! fixed RGB, so they follow whatever theme the user's terminal has (pywal,
//! Catppuccin, a wallpaper-driven setup...). `anstream` strips them when the
//! output is not a terminal or `NO_COLOR` is set.

use std::path::Path;

/// `println!` to a colour-aware stdout that ignores a closed pipe (`| head`).
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(anstream::stdout(), $($t)*);
    }};
}

/// Same for stderr.
macro_rules! err {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(anstream::stderr(), $($t)*);
    }};
}

pub(crate) use {err, out};

use anstyle::{AnsiColor, Effects, Style};

pub fn style(color: AnsiColor) -> Style {
    Style::new().fg_color(Some(color.into()))
}

pub fn bold() -> Style {
    Style::new().effects(Effects::BOLD)
}

pub fn dim() -> Style {
    Style::new().effects(Effects::DIMMED)
}

pub fn paint(style: Style, text: impl std::fmt::Display) -> String {
    format!("{style}{text}{style:#}")
}

pub fn ok(text: impl std::fmt::Display) -> String {
    paint(style(AnsiColor::Green), text)
}

pub fn warn(text: impl std::fmt::Display) -> String {
    paint(style(AnsiColor::Yellow), text)
}

pub fn info(text: impl std::fmt::Display) -> String {
    paint(style(AnsiColor::Cyan), text)
}

/// "just now", "5 min ago", "3 h ago", "2 d ago".
pub fn ago(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => "just now".to_string(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

pub fn faint(text: impl std::fmt::Display) -> String {
    paint(dim(), text)
}

pub fn strong(text: impl std::fmt::Display) -> String {
    paint(bold(), text)
}

/// `/home/me/Documents/x` -> `~/Documents/x`.
pub fn tilde(path: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(rest) = path.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rest.display())
            };
        }
    }
    path.display().to_string()
}

/// The last two folder names: `Estructura de Datos/Tema4`.
pub fn label(dir: &Path) -> String {
    let mut parts: Vec<String> = dir
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .rev()
        .take(2)
        .collect();
    parts.reverse();
    parts.join("/")
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A bar of `width` cells filled in proportion to `value / max`.
pub fn bar(value: f64, max: f64, width: usize) -> String {
    let filled = if max > 0.0 { ((value / max) * width as f64).round() as usize } else { 0 };
    let filled = filled.min(width);
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_keeps_two_levels() {
        assert_eq!(label(Path::new("/a/Universidad/Estructura de Datos/Tema4")), "Estructura de Datos/Tema4");
        assert_eq!(label(Path::new("/Logica")), "Logica");
    }

    #[test]
    fn bar_is_proportional() {
        assert_eq!(bar(5.0, 10.0, 10), "█████░░░░░");
        assert_eq!(bar(0.0, 0.0, 4), "░░░░");
        assert_eq!(bar(20.0, 10.0, 4), "████");
    }

    #[test]
    fn ago_picks_a_sensible_unit() {
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(300), "5 min ago");
        assert_eq!(ago(7200), "2 h ago");
        assert_eq!(ago(3 * 86_400), "3 d ago");
        assert_eq!(ago(-4), "just now");
    }
}
