//! Material Design 3 (Material You) declarative theme.
//! Token values follow MD3 tonal palettes: surface / surface-container /
//! primary / secondary / on-surface roles, mapped onto Meridian's tokens.

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Palette {
    #[default]
    Teal,
    Baseline,
    Forest,
    Amber,
}

#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    palette: Palette,
    button_style: String,
    glass_blur: f64,
    wallpaper_enabled: bool,
    wallpaper_url: String,
    wallpaper_opacity: f64,
    wallpaper_blur: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            palette: Palette::Teal,
            button_style: "default".into(),
            glass_blur: 20.0,
            wallpaper_enabled: false,
            wallpaper_url: String::new(),
            wallpaper_opacity: 30.0,
            wallpaper_blur: 2.0,
        }
    }
}

/// One MD3 color scheme, light or dark.
struct Scheme {
    /// MD3 `surface`
    canvas: &'static str,
    /// MD3 `surface-container-low`
    elevated: &'static str,
    /// MD3 `surface-container-high`
    popover: &'static str,
    /// MD3 `primary`
    accent: &'static str,
    /// MD3 `secondary`
    secondary: &'static str,
    /// MD3 `on-surface`, `on-surface-variant`, `outline`
    ink: [&'static str; 3],
    /// MD3 `outline-variant` as rgba for hairlines
    line: &'static str,
    stronger: &'static str,
    subtle: &'static str,
}

fn schemes(palette: &Palette) -> (Scheme, Scheme) {
    match palette {
        // Seed #0E7490-ish teal, MD3 tonal ramp.
        // Revised after user feedback: neutral surfaces (posters carry the
        // colour), deep teal #0E7490 only as accent; no mint wash in light
        // mode and no bright cyan in dark mode.
        Palette::Teal => (
            Scheme {
                canvas: "#F6F7F7",
                elevated: "#FFFFFF",
                popover: "#EEF1F1",
                accent: "#0E7490",
                secondary: "#4A6364",
                ink: ["#191D1E", "#454E50", "#687174"],
                line: "#D8DEDE4d",
                stronger: "#68717480",
                subtle: "#0E749014",
            },
            Scheme {
                canvas: "#101214",
                elevated: "#1A1D20",
                popover: "#23272C",
                accent: "#5FB8CC",
                secondary: "#8FB6BE",
                ink: ["#ECEEF0", "#C3C9CE", "#9AA3AB"],
                line: "#2E33384d",
                stronger: "#9AA3AB80",
                subtle: "#5FB8CC14",
            },
        ),
        // MD3 baseline seed #6750A4.
        Palette::Baseline => (
            Scheme {
                canvas: "#FEF7FF",
                elevated: "#F7F2FA",
                popover: "#EDE7F0",
                accent: "#6750A4",
                secondary: "#625B71",
                ink: ["#1D1B20", "#49454F", "#79747E"],
                line: "#CAC4D04d",
                stronger: "#79747E80",
                subtle: "#6750A414",
            },
            Scheme {
                canvas: "#141218",
                elevated: "#1D1B20",
                popover: "#26232B",
                accent: "#D0BCFF",
                secondary: "#CCC2DC",
                ink: ["#E6E0E9", "#CAC4D0", "#938F99"],
                line: "#49454F4d",
                stronger: "#938F9980",
                subtle: "#D0BCFF14",
            },
        ),
        Palette::Forest => (
            Scheme {
                canvas: "#F5FBF2",
                elevated: "#EDF5EA",
                popover: "#E3EDE0",
                accent: "#386A20",
                secondary: "#55624C",
                ink: ["#191D17", "#424940", "#727970"],
                line: "#C2C9BB4d",
                stronger: "#72797080",
                subtle: "#386A2014",
            },
            Scheme {
                canvas: "#10140F",
                elevated: "#191D17",
                popover: "#22281F",
                accent: "#9ED67F",
                secondary: "#BCCBB2",
                ink: ["#E1E4DB", "#C2C9BB", "#8C9387"],
                line: "#4249404d",
                stronger: "#8C938780",
                subtle: "#9ED67F14",
            },
        ),
        Palette::Amber => (
            Scheme {
                canvas: "#FFF8F4",
                elevated: "#FBF0E9",
                popover: "#F4E6DD",
                accent: "#9A4600",
                secondary: "#77573E",
                ink: ["#221A14", "#534439", "#857468"],
                line: "#D8C2B44d",
                stronger: "#85746880",
                subtle: "#9A460014",
            },
            Scheme {
                canvas: "#19120D",
                elevated: "#221A14",
                popover: "#2E241C",
                accent: "#FFB786",
                secondary: "#E7BFA7",
                ink: ["#F0DFD3", "#D8C2B4", "#A08D80"],
                line: "#5344394d",
                stronger: "#A08D8080",
                subtle: "#FFB78614",
            },
        ),
    }
}

fn tokens(s: Scheme, dark: bool) -> Value {
    let glass = format!("{}D9", s.elevated);
    json!({
        "--mrd-bg-canvas": s.canvas,
        "--mrd-bg-elevated": s.elevated,
        "--mrd-bg-popover": s.popover,
        "--mrd-bg-surface": glass,
        "--mrd-bg-glass": glass,
        "--mrd-bg-subtle": s.subtle,
        "--mrd-border-subtle": s.line,
        "--mrd-border-strong": s.stronger,
        "--mrd-border-glass-highlight": if dark { "#ffffff26" } else { "#ffffff80" },
        "--mrd-text-primary": s.ink[0],
        "--mrd-text-secondary": s.ink[1],
        "--mrd-text-tertiary": s.ink[2],
        "--mrd-accent": s.accent,
        "--mrd-accent-hover": s.accent,
        "--mrd-accent-soft": format!("{}24", s.accent),
        "--mrd-glow-1": format!("{}33", s.accent),
        "--mrd-glow-2": format!("{}33", s.secondary),
        "--mrd-btn-gradient": format!("linear-gradient(135deg, {}, {})", s.accent, s.secondary),
        "--mrd-btn-border": format!("{}59", s.secondary),
        "--mrd-btn-shadow": if dark {
            "0 1px 2px #00000066, inset 0 1px 0 #ffffff1f"
        } else {
            "0 1px 2px #00000026, inset 0 1px 0 #ffffff8c"
        },
    })
}

fn wallpaper_url(custom: &str, seed: u64) -> String {
    let url = custom.trim();
    if url.is_empty() || seed == 0 {
        return url.to_owned();
    }
    let (base, fragment) = url.split_once('#').unwrap_or((url, ""));
    let sep = if base.contains('?') { '&' } else { '?' };
    let revised = format!("{base}{sep}t={seed}");
    if fragment.is_empty() {
        revised
    } else {
        format!("{revised}#{fragment}")
    }
}

/// Build both palettes so changing the browser's light/dark choice needs no WASM call.
pub fn resolve(config: &str, seed: u64) -> Value {
    let cfg: Settings = serde_json::from_str(config).unwrap_or_default();
    let (light, dark) = schemes(&cfg.palette);
    let blur = cfg.glass_blur.clamp(0.0, 48.0);
    let wallpaper = cfg.wallpaper_enabled && !cfg.wallpaper_url.trim().is_empty();
    json!({
        "button_style": if cfg.button_style == "anime" { "anime" } else { "default" },
        "light_tokens": tokens(light, false),
        "dark_tokens": tokens(dark, true),
        "glass": { "blur_px": blur, "saturate_pct": 140, "surface_blur_px": (blur * 0.66).min(36.0) },
        "wallpaper": wallpaper.then(|| json!({
            "url": wallpaper_url(&cfg.wallpaper_url, seed),
            "opacity": cfg.wallpaper_opacity.clamp(10.0, 90.0) / 100.0,
            "blur_px": cfg.wallpaper_blur.clamp(0.0, 24.0),
            "overlay_light": "rgba(255, 255, 255, 0.16)",
            "overlay_dark": "rgba(0, 0, 0, 0.28)",
            "position": "center",
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_schema_for_each_palette() {
        let schema: Value = serde_json::from_str(include_str!("../ui/schema.json")).unwrap();
        let options = schema["sections"][0]["fields"][0]["options"]
            .as_array()
            .unwrap();
        let accents: Vec<_> = options
            .iter()
            .map(|opt| {
                let spec = resolve(&json!({ "palette": opt["value"] }).to_string(), 0);
                assert_ne!(
                    spec["light_tokens"]["--mrd-accent"],
                    spec["dark_tokens"]["--mrd-accent"]
                );
                spec["light_tokens"]["--mrd-accent"].clone()
            })
            .collect();
        assert_eq!(accents, ["#0E7490", "#6750A4", "#386A20", "#9A4600"]);
    }

    #[test]
    fn defaults_have_no_wallpaper() {
        let spec = resolve("{}", 0);
        assert!(spec["wallpaper"].is_null());
        assert_eq!(spec["button_style"], "default");
        assert_eq!(spec["light_tokens"]["--mrd-accent"], "#0E7490");
    }

    #[test]
    fn wallpaper_needs_url_and_refresh_seed() {
        let on = resolve(
            r#"{"wallpaper_enabled":true,"wallpaper_url":"https://example.com/a.jpg"}"#,
            3,
        );
        assert_eq!(on["wallpaper"]["url"], "https://example.com/a.jpg?t=3");
        let empty = resolve(r#"{"wallpaper_enabled":true,"wallpaper_url":"  "}"#, 3);
        assert!(empty["wallpaper"].is_null());
    }
}
