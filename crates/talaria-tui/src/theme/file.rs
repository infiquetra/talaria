//! Resolve the automatic appearance and selected theme files against the same palette.

use super::{
    ColorDepth, Polarity, Rgb, Skin, Theme, ThemeInputs, color, contrast, roles, surfaces,
};
use ratatui::style::{Color, Modifier, Style};
use std::collections::BTreeMap;
pub use talaria_app::theme_file::BorderPreset;
use talaria_app::theme_file::{
    Base, CatalogueEntry, ColorValue, PALETTE_SLOTS, StyleFields, ThemeFile, catalogue,
};
use talaria_core::appearance::ThemeFileReport;

type Sources = BTreeMap<String, String>;
const FIELDS: [&str; 9] = [
    "fg",
    "bg",
    "underline_color",
    "bold",
    "dim",
    "italic",
    "underline",
    "reverse",
    "strikethrough",
];
const ATTRIBUTES: [(&str, Modifier); 6] = [
    ("bold", Modifier::BOLD),
    ("dim", Modifier::DIM),
    ("italic", Modifier::ITALIC),
    ("underline", Modifier::UNDERLINED),
    ("reverse", Modifier::REVERSED),
    ("strikethrough", Modifier::CROSSED_OUT),
];

/// Resolved catalogue and the styles used by the current inline surfaces.
pub struct ThemeFileResolution {
    pub theme: Theme,
    pub elements: BTreeMap<String, Style>,
    pub report: Option<ThemeFileReport>,
    pub border: BorderPreset,
}

impl ThemeFileResolution {
    /// The live viewport needs its own surface when a theme and the physical terminal have
    /// opposite backgrounds. Finished lines still belong to the terminal's native history.
    pub fn inline_canvas(&self, terminal: super::TerminalColors) -> Option<(Style, super::Rgb)> {
        let report = self.report.as_ref()?;
        if !self.theme.color {
            return None;
        }
        let (observed, source) = super::detect::polarity(
            None,
            &super::detect::EnvView::default(),
            super::ThemeMode::Auto,
            &terminal,
        );
        let polarity = if source == super::PolaritySource::Default {
            self.theme.report.polarity.0
        } else {
            observed
        };
        if !matches!(
            (report.base.as_str(), polarity),
            ("light", Polarity::Dark) | ("dark", Polarity::Light)
        ) {
            return None;
        }
        let background = match source {
            super::PolaritySource::TerminalBackground(rgb) => rgb,
            _ if polarity == Polarity::Light => super::LIGHT_REFERENCE,
            _ => super::DARK_REFERENCE,
        };
        let style = *self.elements.get("transcript.background")?;
        Some((style, background))
    }
}

/// Resolve both the automatic appearance and named files through the same catalogue.
pub fn resolve_with_theme_file(
    inputs: &ThemeInputs<'_>,
    file: &ThemeFile,
    report_file: bool,
    skin: Option<&Skin>,
) -> ThemeFileResolution {
    let mut theme = super::resolve_roles(inputs, if skin.is_some() { &PALETTE_SLOTS } else { &[] });
    if !file.follow_hermes_skin && inputs.skin.is_some() && theme.report.not_applied.is_none() {
        theme.report.not_applied = Some(super::NotAppliedReason::FollowOff);
    }
    let polarity = inputs.polarity.0;
    let base = match (file.extends, skin, polarity) {
        (Base::Terminal, Some(_), Polarity::Dark) => Base::Dark,
        (Base::Terminal, Some(_), Polarity::Light) => Base::Light,
        (base, _, _) => base,
    };
    let mut palette = palette(base, polarity);
    let mut skin_slots = Vec::new();
    if let Some(skin) = skin {
        for slot in PALETTE_SLOTS {
            if let Some(Rgb(r, g, b)) = roles::skin_color(skin, polarity, slot) {
                palette.insert(slot.into(), Color::Rgb(r, g, b));
                skin_slots.push(slot);
            }
        }
    }
    for (slot, value) in &file.palette {
        // File validation forbids references in the palette itself.
        palette.insert(slot.clone(), value_color(value, &BTreeMap::new()));
    }
    let canvases = [palette["background"], palette["surface"]];
    let mut report = ThemeFileReport {
        file: file.name.clone().unwrap_or_default(),
        source: None,
        base: file.extends.as_str().into(),
        skin_participates: skin.is_some(),
        sources: BTreeMap::new(),
        warnings: Vec::new(),
        unknown_contrast: Vec::new(),
    };
    let mut elements = BTreeMap::new();
    for entry in catalogue() {
        let (mut style, mut sources) =
            element_base(entry, file, &palette, &skin_slots, report_file);
        let inherited_skin = skin.filter(|_| !file.palette.contains_key(role_slot(entry.role)));
        if let Some(skin) = inherited_skin {
            let foreground = surfaces::SURFACE_BINDINGS
                .iter()
                .find(|(_, token)| *token == entry.token)
                .and_then(|(field, _)| skin_role(field))
                .and_then(|role| roles::skin_color(skin, polarity, role));
            if let Some(Rgb(r, g, b)) = foreground {
                // The existing bridge explicitly clears dim when it supplies a foreground.
                style = style.fg(Color::Rgb(r, g, b)).remove_modifier(Modifier::DIM);
                if report_file {
                    sources.insert("fg".into(), "skin".into());
                }
            }
        }
        let role = file.roles.get(entry.role);
        let element = file.elements.get(entry.token);
        if let Some(fields) = role {
            patch(
                &mut style,
                &mut sources,
                fields,
                &format!("roles.{}", entry.role),
                &palette,
            );
        }
        if let Some(fields) = element {
            patch(
                &mut style,
                &mut sources,
                fields,
                &format!("elements.{}", entry.token),
                &palette,
            );
            if entry.reserved {
                report.warnings.push(format!(
                    "{} is reserved; its drawing is not implemented",
                    entry.token
                ));
            }
        }
        let mut overrides = role.into_iter().chain(element);
        let authored_underline = overrides
            .clone()
            .any(|fields| fields.underline_color.is_some());
        constrain(
            &mut style,
            &mut sources,
            inputs.depth.0,
            entry.role,
            canvases,
        );
        if inherited_skin.is_some() && !overrides.any(|fields| fields.fg.is_some()) {
            lift_skin_ink(&mut style, entry.role, inputs.depth.0);
        }
        if !authored_underline {
            style.underline_color = style.fg;
            if report_file {
                let source = sources.get("fg").cloned().unwrap_or_else(|| "base".into());
                sources.insert("underline_color".into(), source);
            }
        }
        elements.insert(entry.token.into(), style);
        if report_file {
            report.sources.insert(entry.token.into(), sources);
        }
    }
    for (line, inks) in surfaces::ROW_TINTS {
        let sources = report_file.then_some(&mut report.sources);
        row_tint(line, inks, file, inputs.depth.0, &mut elements, sources);
    }
    if report_file {
        contrast::diagnose(&elements, inputs, &mut report);
    }
    let tonal = base != Base::Terminal && theme.color;
    if report_file || tonal {
        surfaces::apply(
            &mut theme,
            &elements,
            report_file.then_some(&report.sources),
        );
        let inline_override = |token| {
            file.elements.contains_key(token).then(|| Style {
                bg: None,
                ..elements[token]
            })
        };
        theme.status.model = inline_override("status.model");
        theme.tool.shell_operator =
            inline_override("tool.shell.operator").or(tonal.then_some(theme.tool.subject));
    }
    ThemeFileResolution {
        theme,
        elements,
        report: report_file.then_some(report),
        border: file.chrome.border,
    }
}

fn palette(base: Base, polarity: Polarity) -> BTreeMap<String, Color> {
    let values = match base {
        Base::Dark => [
            0x101014, 0x202024, 0xf4f4f4, 0xc4c4c4, 0xa8a8a8, 0xa0a0a0, 0xaaccff, 0x80dcff,
            0xa0e0a0, 0xffe080, 0xffa0a0, 0xffe080,
        ],
        Base::Light => [
            0xffffff, 0xf0f0f0, 0x161616, 0x484848, 0x606060, 0x707070, 0x174a8b, 0x005b70,
            0x236624, 0x714b00, 0x9b2424, 0x714b00,
        ],
        Base::Terminal => [0; 12],
    };
    // On native surfaces the terminal owns the actual values of these names.
    // Choose the dark or bright bank according to the detected background.
    use Color::{
        Black, Blue, DarkGray, Gray, Green, LightCyan, LightGreen, LightRed, Magenta, Red, Reset,
        Yellow,
    };
    let terminal = match polarity {
        Polarity::Dark => [
            Reset, Reset, Reset, Gray, Gray, Gray, Yellow, LightCyan, LightGreen, Yellow, LightRed,
            Yellow,
        ],
        Polarity::Light => [
            Reset, Reset, Reset, Black, Black, DarkGray, Blue, Magenta, Green, Red, Red, Blue,
        ],
    };
    PALETTE_SLOTS
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            let value = values[index];
            let color = if base == Base::Terminal {
                terminal[index]
            } else {
                Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
            };
            ((*slot).into(), color)
        })
        .collect()
}

fn role_slot(role: &str) -> &str {
    match role {
        "background" | "surface" | "text" => "foreground",
        "selection" | "focus" => "background",
        role => role,
    }
}

/// Check the actual pair, including selection ink on its accent fill. Leave authored
/// foregrounds to the file layers, which are diagnosed without rewriting their colours.
fn lift_skin_ink(style: &mut Style, role: &str, depth: ColorDepth) {
    let (Some(ink), Some(fill)) = (
        contrast::measurable(style.fg),
        contrast::measurable(style.bg),
    ) else {
        return;
    };
    let floor = if role == "border" { 3.0 } else { 4.5 };
    if color::contrast_ratio(ink, fill) >= floor {
        return;
    }
    let mut lifted = color::ensure_contrast(ink, fill, floor);
    // On a midtone even white can fall short. Black then has the higher contrast.
    if color::contrast_ratio(lifted, fill) < floor {
        lifted = Rgb(0, 0, 0);
    }
    style.fg = color::depth_color(lifted, depth);
    if let Some(Color::Indexed(nearest)) = style.fg
        && color::contrast_ratio(color::indexed_rgb(nearest), fill) < floor
    {
        // Rounding each channel can lose the contrast just gained. Choose the
        // nearest readable swatch, excluding the terminal's configurable bank.
        let distance = |index: &u8| {
            let Rgb(r, g, b) = color::indexed_rgb(*index);
            let square = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
            square(r, lifted.0) + square(g, lifted.1) + square(b, lifted.2)
        };
        if let Some(index) = (16..=255)
            .filter(|&index| color::contrast_ratio(color::indexed_rgb(index), fill) >= floor)
            .min_by_key(distance)
        {
            style.fg = Some(Color::Indexed(index));
        }
    }
}

fn palette_source(file: &ThemeFile, skin_slots: &[&str], slot: &str) -> String {
    if file.palette.contains_key(slot) {
        format!("palette.{slot}")
    } else if skin_slots.contains(&slot) {
        "skin".into()
    } else {
        "base".into()
    }
}

fn element_base(
    entry: &CatalogueEntry,
    file: &ThemeFile,
    palette: &BTreeMap<String, Color>,
    skin_slots: &[&str],
    report_file: bool,
) -> (Style, Sources) {
    let slot = role_slot(entry.role);
    let foreground = palette.get(slot).copied().unwrap_or(Color::Reset);
    let background_slot = match entry.role {
        "selection" | "focus" => "accent",
        "background" => "background",
        "surface" => "surface",
        _ => entry.area,
    };
    let background = palette
        .get(background_slot)
        .copied()
        .unwrap_or(Color::Reset);
    let mut style = Style::default().fg(foreground).bg(background);
    for (field, modifier) in ATTRIBUTES {
        if entry
            .attributes
            .split(',')
            .any(|attribute| attribute == field)
        {
            style = style.add_modifier(modifier);
        }
    }
    if !report_file {
        return (style, Sources::new());
    }
    let mut sources: Sources = FIELDS.map(|field| (field.into(), "base".into())).into();
    sources.insert("fg".into(), palette_source(file, skin_slots, slot));
    sources.insert(
        "bg".into(),
        palette_source(file, skin_slots, background_slot),
    );
    if !matches!(entry.role, "selection" | "focus")
        && let Some(background) = file
            .roles
            .get(entry.area)
            .and_then(|fields| fields.bg.as_ref())
    {
        style.bg = Some(value_color(background, palette));
        sources.insert("bg".into(), format!("roles.{}.bg", entry.area));
    }
    (style, sources)
}

fn value_color(value: &ColorValue, palette: &BTreeMap<String, Color>) -> Color {
    match value {
        ColorValue::Default => Color::Reset,
        ColorValue::Rgb(r, g, b) => Color::Rgb(*r, *g, *b),
        ColorValue::Ansi(index) => color::ansi_color(*index),
        ColorValue::Index(index) => Color::Indexed(*index),
        ColorValue::Palette(slot) => palette.get(slot).copied().unwrap_or(Color::Reset),
    }
}

fn patch(
    style: &mut Style,
    sources: &mut Sources,
    fields: &StyleFields,
    prefix: &str,
    palette: &BTreeMap<String, Color>,
) {
    for (name, value, target) in [
        ("fg", fields.fg.as_ref(), &mut style.fg),
        ("bg", fields.bg.as_ref(), &mut style.bg),
        (
            "underline_color",
            fields.underline_color.as_ref(),
            &mut style.underline_color,
        ),
    ] {
        if let Some(value) = value {
            *target = Some(value_color(value, palette));
            sources.insert(name.into(), format!("{prefix}.{name}"));
        }
    }
    let values = [
        fields.bold,
        fields.dim,
        fields.italic,
        fields.underline,
        fields.reverse,
        fields.strikethrough,
    ];
    for ((name, modifier), value) in ATTRIBUTES.into_iter().zip(values) {
        if let Some(value) = value {
            *style = if value {
                style.add_modifier(modifier)
            } else {
                style.remove_modifier(modifier)
            };
            sources.insert(name.into(), format!("{prefix}.{name}"));
        }
    }
}

fn constrain(
    style: &mut Style,
    sources: &mut Sources,
    depth: ColorDepth,
    role: &str,
    canvases: [Color; 2],
) {
    let authored = *style;
    for (name, target) in [
        ("fg", &mut style.fg),
        ("bg", &mut style.bg),
        ("underline_color", &mut style.underline_color),
    ] {
        let converted = target.and_then(|color| color::constrain_color(color, depth));
        if *target != converted {
            sources.insert(name.into(), "constraints".into());
            *target = converted;
        }
    }
    if depth == ColorDepth::Ansi16
        && let Some(ink) = contrast::ansi16_ink(authored, *style, role, canvases)
    {
        style.fg = Some(ink);
        if authored.underline_color == authored.fg {
            style.underline_color = style.fg;
        }
    }
    if matches!(depth, ColorDepth::Ansi16 | ColorDepth::None)
        && matches!(role, "selection" | "focus")
    {
        *style = style.add_modifier(Modifier::REVERSED);
        sources.insert("reverse".into(), "constraints".into());
    }
}

/// How far a default row tint moves a channel of the surface, strongest first.
const TINT_REACH: [f64; 3] = [28.0, 20.0, 12.0];

/// Settle the background of one full-screen diff row tint. Only its background is used.
///
/// A background the file sets for the token is kept as written. Otherwise, at true colour, the
/// tint is worked out from the row's own colour and the surface the diff is drawn on. The
/// 256-colour palette has no shade that is both visible and readable on most themes, so there a
/// row is tinted only when the file says so. At 16 colours the nearest swatch would be a solid
/// block of colour, so there is no tint, whatever the file says.
fn row_tint(
    line: &str,
    inks: [&str; 2],
    file: &ThemeFile,
    depth: ColorDepth,
    elements: &mut BTreeMap<String, Style>,
    sources: Option<&mut BTreeMap<String, Sources>>,
) {
    let authored = file
        .elements
        .get(line)
        .is_some_and(|fields| fields.bg.is_some());
    // `Reset` is how a file writes "default": the row keeps the surface's own fill.
    let (tint, source) = match depth {
        ColorDepth::None => (None, "constraints"),
        ColorDepth::Ansi16 => (Some(Color::Reset), "constraints"),
        _ if authored => return,
        ColorDepth::Ansi256 => (Some(Color::Reset), "constraints"),
        ColorDepth::TrueColor => (
            Some(default_tint(inks, elements).unwrap_or(Color::Reset)),
            "base",
        ),
    };
    if let Some(style) = elements.get_mut(line) {
        style.bg = tint;
    }
    if let Some(fields) = sources.and_then(|sources| sources.get_mut(line)) {
        fields.insert("bg".into(), source.into());
    }
}

/// The surface leaned toward the hue of the row's text, at the strongest reach that keeps the
/// row readable: every ink that reads at 4.5:1 on the plain surface still does on the tint.
/// `None` when a colour cannot be measured, the ink is grey, or no reach keeps the row readable.
fn default_tint(inks: [&str; 2], elements: &BTreeMap<String, Style>) -> Option<Color> {
    let ink = |token: &str| contrast::measurable(elements.get(token)?.fg);
    let canvas = contrast::measurable(elements.get(surfaces::ROW_CANVAS)?.bg)?;
    let hue = ink(inks[0])?;
    let readable: Vec<_> = inks
        .into_iter()
        .chain([surfaces::ROW_GUTTER])
        .filter_map(ink)
        .filter(|ink| color::contrast_ratio(*ink, canvas) >= 4.5)
        .collect();
    TINT_REACH.into_iter().find_map(|reach| {
        let tint = lean(canvas, hue, reach)?;
        readable
            .iter()
            .all(|ink| color::contrast_ratio(*ink, tint) >= 4.5)
            .then_some(Color::Rgb(tint.0, tint.1, tint.2))
    })
}

/// `canvas` moved toward the hue of `ink` by at most `reach` on a channel, at the same
/// brightness. Mixing the ink in instead would move the surface toward the text and cost the
/// text its contrast. `None` when the ink is too grey to have a hue.
fn lean(canvas: color::Rgb, ink: color::Rgb, reach: f64) -> Option<color::Rgb> {
    let luma = 255.0 * color::luma709(ink);
    let lean = [ink.0, ink.1, ink.2].map(|channel| f64::from(channel) - luma);
    let widest = lean
        .iter()
        .fold(0.0_f64, |widest, lean| widest.max(lean.abs()));
    if widest < 8.0 {
        return None;
    }
    let shift = |channel: u8, lean: f64| {
        (f64::from(channel) + lean * reach / widest)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Some(color::Rgb(
        shift(canvas.0, lean[0]),
        shift(canvas.1, lean[1]),
        shift(canvas.2, lean[2]),
    ))
}

fn skin_role(field: &str) -> Option<&'static str> {
    Some(match field {
        "markdown.heading1" | "markdown.heading2" | "markdown.heading3" => "primary",
        "markdown.inline_code" | "markdown.link_text" | "status.accent" => "accent",
        "markdown.quote_bar"
        | "markdown.rule"
        | "markdown.table_border"
        | "markdown.code_label"
        | "composer.border" => "border",
        "composer.marker" => "prompt",
        "reasoning" => "thinking",
        "tool.glyph_running" => "tool",
        "tool.glyph_ok" => "ok",
        "tool.glyph_failed" | "tool.error" => "error",
        "tool.glyph_muted" | "tool.meta" | "tool.line_number" | "tool.diff_note" => "muted",
        "tool.diff_added" | "tool.diff_added_word" => "diff added",
        "tool.diff_removed" | "tool.diff_removed_word" => "diff removed",
        "tool.diff_hunk" => "diff hunk",
        "tool.diff_file" => "diff file",
        "status.text" => "status text",
        "status.muted" | "status.separator" => "status muted",
        "status.success" => "status success",
        "status.warning" => "status warning",
        "status.error" => "status error",
        "status.attention" => "status attention",
        _ => return None,
    })
}
