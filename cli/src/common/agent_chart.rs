use std::collections::{BTreeMap, HashMap};

use chrono::{Local, NaiveDate, TimeZone};

use crate::common::accounts::AgentRun;
use crate::common::parse::tool_name_without_its_server;

pub const CHART_HEIGHT: f64 = 240.0;
const PLOT_LEFT: f64 = 52.0;
const PLOT_RIGHT: f64 = 12.0;
const PLOT_TOP: f64 = 8.0;
const PLOT_BOTTOM: f64 = 26.0;
const AXIS_LABEL_MIN_SPACING: f64 = 64.0;
const AXIS_LABEL_BELOW_THE_BASELINE: f64 = 17.0;
const AXIS_LABEL_LEFT_OF_THE_PLOT: f64 = 8.0;
const AXIS_LABEL_TEXT_CENTRE: f64 = 4.0;
const AGENT_DOT_RADIUS: f64 = 2.5;
const SHARE_OF_A_DAY_THE_DOTS_SPREAD_OVER: f64 = 0.7;
const SHARE_OF_A_DAY_THE_MEDIAN_SPANS: f64 = 0.9;
const GOLDEN_RATIO_FRACTION: f64 = 0.618_033_988_7;
const SESSIONS_COLOURED_BY_NAME: usize = 8;
const SESSION_COLOUR_PAIRS_TOLD_APART: [(usize, usize); 21] = [
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (1, 7),
    (1, 8),
    (2, 3),
    (2, 4),
    (2, 5),
    (2, 6),
    (2, 7),
    (3, 4),
    (3, 8),
    (4, 5),
    (4, 8),
    (5, 6),
    (5, 8),
    (6, 7),
    (6, 8),
    (7, 8),
];
const SESSION_AREA_PADDING: f64 = AGENT_DOT_RADIUS + 3.0;
const SESSION_ID_SHOWN_FOR_AN_UNTITLED_SESSION: usize = 8;
const JOB_NAMES: [(&str, &str); 4] = [
    ("reads", "Reading"),
    ("reviews", "Reviewing"),
    ("writes", "Writing"),
    ("other", "Other"),
];
const COMPACT_UNITS: [(f64, &str); 4] = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
const SIGNIFICANT_DIGITS_OF_A_COMPACT_NUMBER: i32 = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum Audience {
    ThePage,
    APicture,
}

pub struct ColouredSession {
    pub session_id: String,
    pub title: String,
    pub agents: usize,
    pub tokens: i64,
    pub slot: usize,
    first_day: NaiveDate,
    last_day: NaiveDate,
}

pub struct DayOfAgents<'runs> {
    pub day: NaiveDate,
    pub agents: Vec<&'runs AgentRun>,
    pub median_tokens: f64,
}

pub struct TokensPerAgentChart<'runs> {
    pub width: f64,
    pub marks: String,
    pub sessions: Vec<ColouredSession>,
    pub days: Vec<DayOfAgents<'runs>>,
}

struct Plot {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    baseline: f64,
}

pub fn draw_tokens_per_agent(
    agent_runs: &[AgentRun],
    chart_width: f64,
    audience: Audience,
) -> TokensPerAgentChart<'_> {
    let days = agents_by_local_day(agent_runs);
    let sessions = sessions_that_spent_the_most_through_agents(agent_runs);
    if days.is_empty() {
        return TokensPerAgentChart {
            width: chart_width,
            marks: String::new(),
            sessions,
            days,
        };
    }
    let plot = Plot {
        left: PLOT_LEFT,
        top: PLOT_TOP,
        width: chart_width - PLOT_LEFT - PLOT_RIGHT,
        height: CHART_HEIGHT - PLOT_TOP - PLOT_BOTTOM,
        baseline: CHART_HEIGHT - PLOT_BOTTOM,
    };
    let fewest_tokens = agent_runs
        .iter()
        .map(|run| run.tokens)
        .min()
        .unwrap_or(1)
        .max(1);
    let most_tokens = agent_runs
        .iter()
        .map(|run| run.tokens)
        .max()
        .unwrap_or(1)
        .max(1);
    let ticks = powers_of_ten_spanning(fewest_tokens as f64, most_tokens as f64);
    let log_of_lowest_tick = ticks[0].log10();
    let log_span = ticks[ticks.len() - 1].log10() - log_of_lowest_tick;
    let height_of = |tokens: f64| {
        plot.baseline
            - ((tokens.max(ticks[0]).log10() - log_of_lowest_tick) / log_span) * plot.height
    };
    let mut marks = String::new();
    for (tick_position, tick) in ticks.iter().enumerate() {
        let y = pixels(height_of(*tick));
        let line_class = if tick_position == 0 {
            "baseline"
        } else {
            "gridline"
        };
        marks.push_str(&format!(
            "<line class=\"{line_class}\" x1=\"{}\" x2=\"{}\" y1=\"{y}\" y2=\"{y}\"></line><text x=\"{}\" y=\"{}\" text-anchor=\"end\">{}</text>",
            pixels(plot.left),
            pixels(plot.left + plot.width),
            pixels(plot.left - AXIS_LABEL_LEFT_OF_THE_PLOT),
            pixels(y + AXIS_LABEL_TEXT_CENTRE),
            escape_markup(&compact_number(*tick))
        ));
    }
    let session_by_id: HashMap<&str, &ColouredSession> = sessions
        .iter()
        .map(|session| (session.session_id.as_str(), session))
        .collect();
    let band_width = plot.width / days.len() as f64;
    let mut last_label_centre = f64::NEG_INFINITY;
    let mut marks_under_the_dots = String::new();
    let mut marks_over_everything = String::new();
    for (day_position, day) in days.iter().enumerate() {
        let band_left = plot.left + day_position as f64 * band_width;
        let band_centre = band_left + band_width / 2.0;
        if band_centre - last_label_centre >= AXIS_LABEL_MIN_SPACING {
            last_label_centre = band_centre;
            marks_under_the_dots.push_str(&format!(
                "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
                pixels(band_centre),
                pixels(plot.baseline + AXIS_LABEL_BELOW_THE_BASELINE),
                escape_markup(&format_day(day.day))
            ));
        }
        if audience == Audience::ThePage {
            let day_tip = if day.agents.is_empty() {
                format!("{}\nNo agents", format_weekday_and_day(day.day))
            } else {
                format!(
                    "{}\n{} agents, the middle one spent {} tokens",
                    format_weekday_and_day(day.day),
                    whole_number(day.agents.len() as i64),
                    compact_number(day.median_tokens)
                )
            };
            marks_under_the_dots.push_str(&format!(
                "<rect class=\"hit\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" data-tip=\"{}\"></rect>",
                pixels(band_left),
                pixels(plot.top),
                pixels(band_width),
                pixels(plot.height),
                escape_markup(&day_tip)
            ));
        }
        for session in &sessions {
            let tokens_of_its_agents: Vec<f64> = day
                .agents
                .iter()
                .filter(|run| run.session_id == session.session_id)
                .map(|run| run.tokens as f64)
                .collect();
            if tokens_of_its_agents.is_empty() {
                continue;
            }
            let top = height_of(
                tokens_of_its_agents
                    .iter()
                    .copied()
                    .fold(f64::MIN, f64::max),
            ) - SESSION_AREA_PADDING;
            let bottom = height_of(
                tokens_of_its_agents
                    .iter()
                    .copied()
                    .fold(f64::MAX, f64::min),
            ) + SESSION_AREA_PADDING;
            let area_tip = format!(
                "{}\n{} of its agents started {}\n{} agents and {} tokens in all",
                session.title,
                whole_number(tokens_of_its_agents.len() as i64),
                format_weekday_and_day(day.day),
                whole_number(session.agents as i64),
                compact_number(session.tokens as f64)
            );
            marks_under_the_dots.push_str(&format!(
                "<rect class=\"session-area session-slot-{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}></rect>",
                session.slot,
                pixels(band_left),
                pixels(top),
                pixels(band_width),
                pixels(bottom - top),
                tip_for(audience, &area_tip)
            ));
        }
        for (agent_position, run) in day.agents.iter().enumerate() {
            let spread = ((agent_position as f64 * GOLDEN_RATIO_FRACTION) % 1.0) - 0.5;
            let x = band_centre + spread * band_width * SHARE_OF_A_DAY_THE_DOTS_SPREAD_OVER;
            let dot_class = match session_by_id.get(run.session_id.as_str()) {
                Some(session) => format!("session-slot-{}", session.slot),
                None => "outside-the-shown-sessions".to_string(),
            };
            let description = run
                .description
                .as_deref()
                .filter(|description| !description.is_empty())
                .unwrap_or("Untitled agent");
            let job_and_tokens = format!(
                "{}, {} tokens",
                job_name(&run.job),
                compact_number(run.tokens as f64)
            );
            let dot_tip = [
                Some(description.to_owned()),
                Some(job_and_tokens),
                how_it_was_launched(run),
                Some(format_moment(run.started_ms)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<String>>()
            .join("\n");
            marks_over_everything.push_str(&format!(
                "<circle class=\"dot {dot_class}\" cx=\"{}\" cy=\"{}\" r=\"{AGENT_DOT_RADIUS}\"{}></circle>",
                pixels(x),
                pixels(height_of(run.tokens as f64)),
                tip_for(audience, &dot_tip)
            ));
        }
        if !day.agents.is_empty() {
            let median_half_width = band_width * SHARE_OF_A_DAY_THE_MEDIAN_SPANS / 2.0;
            let median_y = pixels(height_of(day.median_tokens));
            marks_over_everything.push_str(&format!(
                "<line class=\"median\" x1=\"{}\" x2=\"{}\" y1=\"{median_y}\" y2=\"{median_y}\"></line>",
                pixels(band_centre - median_half_width),
                pixels(band_centre + median_half_width)
            ));
        }
    }
    marks.push_str(&marks_under_the_dots);
    marks.push_str(&marks_over_everything);
    TokensPerAgentChart {
        width: chart_width,
        marks,
        sessions,
        days,
    }
}

impl TokensPerAgentChart<'_> {
    pub fn svg_for_the_page(&self) -> String {
        format!(
            "<svg class=\"chart\" width=\"{width}\" height=\"{CHART_HEIGHT}\" viewBox=\"0 0 {width} {CHART_HEIGHT}\" role=\"img\" aria-label=\"Tokens each agent spent, one dot per agent, by the day it started\">{}</svg>",
            self.marks,
            width = pixels(self.width)
        )
    }
}

fn tip_for(audience: Audience, tip: &str) -> String {
    match audience {
        Audience::ThePage => format!(" data-tip=\"{}\"", escape_markup(tip)),
        Audience::APicture => String::new(),
    }
}

fn agents_by_local_day(agent_runs: &[AgentRun]) -> Vec<DayOfAgents<'_>> {
    let mut runs_by_day: BTreeMap<NaiveDate, Vec<&AgentRun>> = BTreeMap::new();
    for run in agent_runs {
        runs_by_day
            .entry(local_day(run.started_ms))
            .or_default()
            .push(run);
    }
    let (Some(first_day), Some(last_day)) = (
        runs_by_day.keys().next().copied(),
        runs_by_day.keys().next_back().copied(),
    ) else {
        return Vec::new();
    };
    first_day
        .iter_days()
        .take_while(|day| *day <= last_day)
        .map(|day| {
            let mut agents = runs_by_day.remove(&day).unwrap_or_default();
            agents.sort_by_key(|run| run.tokens);
            let median_tokens = median_of_sorted(&agents);
            DayOfAgents {
                day,
                agents,
                median_tokens,
            }
        })
        .collect()
}

fn median_of_sorted(sorted_runs: &[&AgentRun]) -> f64 {
    if sorted_runs.is_empty() {
        return 0.0;
    }
    let middle = sorted_runs.len() / 2;
    if sorted_runs.len() % 2 == 1 {
        sorted_runs[middle].tokens as f64
    } else {
        (sorted_runs[middle - 1].tokens + sorted_runs[middle].tokens) as f64 / 2.0
    }
}

fn sessions_that_spent_the_most_through_agents(agent_runs: &[AgentRun]) -> Vec<ColouredSession> {
    let mut position_of_session: HashMap<&str, usize> = HashMap::new();
    let mut sessions: Vec<ColouredSession> = Vec::new();
    for run in agent_runs {
        let day = local_day(run.started_ms);
        let position = *position_of_session
            .entry(run.session_id.as_str())
            .or_insert_with(|| {
                sessions.push(ColouredSession {
                    session_id: run.session_id.clone(),
                    title: run
                        .session_title
                        .clone()
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| {
                            format!(
                                "Untitled session {}",
                                run.session_id
                                    .chars()
                                    .take(SESSION_ID_SHOWN_FOR_AN_UNTITLED_SESSION)
                                    .collect::<String>()
                            )
                        }),
                    agents: 0,
                    tokens: 0,
                    slot: 0,
                    first_day: day,
                    last_day: day,
                });
                sessions.len() - 1
            });
        let session = &mut sessions[position];
        session.agents += 1;
        session.tokens += run.tokens;
        session.first_day = session.first_day.min(day);
        session.last_day = session.last_day.max(day);
    }
    sessions.sort_by_key(|session| std::cmp::Reverse(session.tokens));
    sessions.truncate(SESSIONS_COLOURED_BY_NAME);
    for coloured_count in 0..sessions.len() {
        let (coloured, rest) = sessions.split_at_mut(coloured_count);
        let session = &mut rest[0];
        let runs_alongside: Vec<usize> = coloured
            .iter()
            .filter(|other| {
                other.first_day <= session.last_day && session.first_day <= other.last_day
            })
            .map(|other| other.slot)
            .collect();
        let unused_slots: Vec<usize> = (1..=SESSIONS_COLOURED_BY_NAME)
            .filter(|slot| !coloured.iter().any(|other| other.slot == *slot))
            .collect();
        let told_apart_from_every_one_alongside = |slot: &usize| {
            runs_alongside.iter().all(|other_slot| {
                let pair = (*slot.min(other_slot), *slot.max(other_slot));
                SESSION_COLOUR_PAIRS_TOLD_APART.contains(&pair)
            })
        };
        session.slot = unused_slots
            .iter()
            .copied()
            .find(told_apart_from_every_one_alongside)
            .unwrap_or(unused_slots[0]);
    }
    sessions
}

fn powers_of_ten_spanning(smallest: f64, largest: f64) -> Vec<f64> {
    let lowest_exponent = smallest.log10().floor() as i32;
    let highest_exponent = (largest.log10().ceil() as i32).max(lowest_exponent + 1);
    (lowest_exponent..=highest_exponent)
        .map(|exponent| 10f64.powi(exponent))
        .collect()
}

fn how_it_was_launched(run: &AgentRun) -> Option<String> {
    let kind = run.kind.as_deref().filter(|kind| !kind.is_empty());
    let tool = run
        .launched_by_tool
        .as_deref()
        .map(tool_name_without_its_server);
    match (kind, tool) {
        (Some(kind), Some(tool)) => Some(format!("{kind}, launched by {tool}")),
        (Some(kind), None) => Some(kind.to_owned()),
        (None, Some(tool)) => Some(format!("Launched by {tool}")),
        (None, None) => None,
    }
}

fn job_name(job: &str) -> &'static str {
    JOB_NAMES
        .iter()
        .find(|(job_key, _)| *job_key == job)
        .map(|(_, name)| *name)
        .unwrap_or("Other")
}

fn local_day(unix_milliseconds: i64) -> NaiveDate {
    Local
        .timestamp_millis_opt(unix_milliseconds)
        .earliest()
        .map(|moment| moment.date_naive())
        .unwrap_or(NaiveDate::MIN)
}

pub fn format_day(day: NaiveDate) -> String {
    day.format("%b %-d").to_string()
}

fn format_weekday_and_day(day: NaiveDate) -> String {
    day.format("%a, %b %-d").to_string()
}

fn format_moment(unix_milliseconds: i64) -> String {
    Local
        .timestamp_millis_opt(unix_milliseconds)
        .earliest()
        .map(|moment| moment.format("%b %-d, %-I:%M %p").to_string())
        .unwrap_or_default()
}

pub fn compact_number(value: f64) -> String {
    for (unit_position, (unit_size, unit_name)) in COMPACT_UNITS.iter().enumerate() {
        if value.abs() >= *unit_size {
            let rounded = round_to_significant_digits(value / unit_size);
            if rounded.abs() >= 1000.0 && unit_position > 0 {
                let (larger_unit_size, larger_unit_name) = COMPACT_UNITS[unit_position - 1];
                return format!(
                    "{}{larger_unit_name}",
                    trimmed(round_to_significant_digits(value / larger_unit_size))
                );
            }
            return format!("{}{unit_name}", trimmed(rounded));
        }
    }
    trimmed(round_to_significant_digits(value))
}

fn round_to_significant_digits(value: f64) -> f64 {
    if value == 0.0 {
        return 0.0;
    }
    let decimals = SIGNIFICANT_DIGITS_OF_A_COMPACT_NUMBER - 1 - value.abs().log10().floor() as i32;
    let scale = 10f64.powi(decimals);
    (value * scale).round() / scale
}

fn trimmed(value: f64) -> String {
    let written = format!("{value:.2}");
    written
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn whole_number(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::new();
    for (digit_position, digit) in digits.chars().enumerate() {
        if digit_position > 0 && (digits.len() - digit_position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if value < 0 {
        format!("-{grouped}")
    } else {
        grouped
    }
}

fn pixels(length: f64) -> f64 {
    (length * 10.0).round() / 10.0
}

pub fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
