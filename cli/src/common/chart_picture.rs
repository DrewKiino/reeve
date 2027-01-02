use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use resvg::{tiny_skia, usvg};

use crate::common::accounts::AgentRun;
use crate::common::agent_chart::{draw_tokens_per_agent, escape_markup, Audience, CHART_HEIGHT};

const SITE_STYLES: &str = include_str!("site/site.css");
const DARK_THEME_OPENING: &str = "@media (prefers-color-scheme: dark)";
const ROOT_RULE_OPENING: &str = ":root {";
const CHART_SELECTOR: &str = ".chart";
const PICTURE_CHART_WIDTH: f64 = 760.0;
const PICTURE_SCALE: f32 = 2.0;
const CARD_PADDING: f64 = 24.0;
const CARD_CORNER_RADIUS: f64 = 12.0;
const TITLE_BASELINE: f64 = 40.0;
const TITLE_FONT_SIZE: f64 = 16.0;
const TITLE_FONT_WEIGHT: u16 = 600;
const CHART_TOP: f64 = 64.0;
const PICTURE_FONT_FAMILY: &str = "Helvetica Neue";
const TOKENS_PER_AGENT_TITLE: &str = "Tokens per agent";
static STYLE_VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"var\((--[a-z0-9-]+)\)").expect("the style variable pattern is valid")
});

pub fn save_tokens_per_agent_picture(
    agent_runs: &[AgentRun],
    picture_path: &Path,
) -> Result<(), String> {
    let chart = draw_tokens_per_agent(agent_runs, PICTURE_CHART_WIDTH, Audience::APicture);
    if chart.days.is_empty() {
        return Err("the database holds no agents to chart".to_string());
    }
    let theme = dark_theme_variables();
    let width = PICTURE_CHART_WIDTH + 2.0 * CARD_PADDING;
    let height = CHART_TOP + CHART_HEIGHT + CARD_PADDING;
    let document = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" font-family=\"{PICTURE_FONT_FAMILY}\">
           <style>{styles}</style>
           <rect x=\"0.5\" y=\"0.5\" width=\"{card_width}\" height=\"{card_height}\" rx=\"{CARD_CORNER_RADIUS}\" fill=\"{surface}\" stroke=\"{border}\"/>
           <text x=\"{CARD_PADDING}\" y=\"{TITLE_BASELINE}\" fill=\"{ink}\" font-size=\"{TITLE_FONT_SIZE}\" font-weight=\"{TITLE_FONT_WEIGHT}\">{title}</text>
           <g class=\"chart\" transform=\"translate({CARD_PADDING}, {CHART_TOP})\">{marks}</g>
         </svg>",
        styles = chart_styles_for(&theme),
        card_width = width - 1.0,
        card_height = height - 1.0,
        surface = theme_variable(&theme, "--surface")?,
        border = theme_variable(&theme, "--border")?,
        ink = theme_variable(&theme, "--ink")?,
        title = escape_markup(TOKENS_PER_AGENT_TITLE),
        marks = chart.marks,
    );
    let mut options = usvg::Options {
        font_family: PICTURE_FONT_FAMILY.to_string(),
        ..usvg::Options::default()
    };
    Arc::make_mut(&mut options.fontdb).load_system_fonts();
    let tree = usvg::Tree::from_str(&document, &options)
        .map_err(|error| format!("the chart's picture cannot be drawn: {error}"))?;
    let picture_size = tree
        .size()
        .to_int_size()
        .scale_by(PICTURE_SCALE)
        .ok_or_else(|| "the chart's picture has no size to draw at".to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(picture_size.width(), picture_size.height())
        .ok_or_else(|| "the chart's picture cannot be given pixels".to_string())?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(PICTURE_SCALE, PICTURE_SCALE),
        &mut pixmap.as_mut(),
    );
    pixmap
        .save_png(picture_path)
        .map_err(|error| format!("{} cannot be written: {error}", picture_path.display()))
}

fn dark_theme_variables() -> HashMap<String, String> {
    let dark_theme_start = SITE_STYLES
        .find(DARK_THEME_OPENING)
        .unwrap_or(SITE_STYLES.len());
    let mut variables = variables_of_the_first_root_rule(&SITE_STYLES[..dark_theme_start]);
    variables.extend(variables_of_the_first_root_rule(
        &SITE_STYLES[dark_theme_start..],
    ));
    variables
}

fn variables_of_the_first_root_rule(styles: &str) -> HashMap<String, String> {
    let Some(rule_start) = styles.find(ROOT_RULE_OPENING) else {
        return HashMap::new();
    };
    let body_start = rule_start + ROOT_RULE_OPENING.len();
    let body_end = styles[body_start..]
        .find('}')
        .map_or(styles.len(), |end| body_start + end);
    styles[body_start..body_end]
        .split(';')
        .filter_map(|declaration| declaration.trim().split_once(':'))
        .filter(|(name, _)| name.trim().starts_with("--"))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect()
}

fn theme_variable(theme: &HashMap<String, String>, name: &str) -> Result<String, String> {
    theme
        .get(name)
        .cloned()
        .ok_or_else(|| format!("the site's styles set no {name}"))
}

fn chart_styles_for(theme: &HashMap<String, String>) -> String {
    top_level_rules(SITE_STYLES)
        .into_iter()
        .filter(|(selectors, _)| {
            selectors.split(',').all(|selector| {
                let selector = selector.trim();
                selector.starts_with(CHART_SELECTOR) && !selector.contains(':')
            })
        })
        .map(|(selectors, body)| {
            let body = STYLE_VARIABLE.replace_all(body, |captures: &regex::Captures| {
                theme.get(&captures[1]).cloned().unwrap_or_default()
            });
            format!("{selectors} {{{body}}}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn top_level_rules(styles: &str) -> Vec<(&str, &str)> {
    let mut rules = Vec::new();
    let mut rest = styles;
    while let Some(opening) = rest.find('{') {
        let selectors = rest[..opening].trim();
        let mut depth = 0;
        let mut closing = None;
        for (offset, character) in rest[opening..].char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        closing = Some(opening + offset);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(closing) = closing else {
            break;
        };
        if !selectors.starts_with('@') {
            rules.push((selectors, &rest[opening + 1..closing]));
        }
        rest = &rest[closing + 1..];
    }
    rules
}
