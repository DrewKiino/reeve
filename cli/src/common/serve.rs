use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::common::accounts::Accounts;
use crate::common::agent_chart::{draw_tokens_per_agent, format_day, Audience};
use crate::common::database::Database;
use crate::common::parse_run::read_new_transcript_lines;
use crate::common::write_lock::WriteLock;

const LOOPBACK_ADDRESS: &str = "127.0.0.1";
const SITE_PAGE: &str = include_str!("site/index.html");
const SITE_STYLES: &str = include_str!("site/site.css");
const SITE_SCRIPT: &str = include_str!("site/site.js");
const HTML_CONTENT_TYPE: &str = "text/html; charset=utf-8";
const STYLES_CONTENT_TYPE: &str = "text/css; charset=utf-8";
const SCRIPT_CONTENT_TYPE: &str = "text/javascript; charset=utf-8";
const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";
const TEXT_CONTENT_TYPE: &str = "text/plain; charset=utf-8";
const SESSION_ROUTE_PREFIX: &str = "/api/session/";
const NARROWEST_CHART: f64 = 320.0;
const WIDEST_CHART: f64 = 4000.0;
const CHART_WIDTH_WHEN_NONE_IS_ASKED: f64 = 760.0;

pub struct Site<'site> {
    pub database: &'site Database,
    pub database_path: &'site Path,
    pub transcript_paths: &'site [PathBuf],
    pub port: u16,
}

struct Reply {
    status_code: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn page(content_type: &'static str, body: &str) -> Reply {
        Reply {
            status_code: 200,
            content_type,
            body: body.as_bytes().to_vec(),
        }
    }

    fn json(value: &Value) -> Reply {
        Reply {
            status_code: 200,
            content_type: JSON_CONTENT_TYPE,
            body: value.to_string().into_bytes(),
        }
    }

    fn refusal(status_code: u16, reason: &str) -> Reply {
        Reply {
            status_code,
            content_type: TEXT_CONTENT_TYPE,
            body: reason.as_bytes().to_vec(),
        }
    }
}

impl Site<'_> {
    pub fn serve(&self) -> Result<(), String> {
        let server = Server::http((LOOPBACK_ADDRESS, self.port)).map_err(|error| {
            format!(
                "port {} on {LOOPBACK_ADDRESS} cannot be opened: {error}",
                self.port
            )
        })?;
        println!("reeve is at {}", self.origin());
        for request in server.incoming_requests() {
            let reply = self.reply_to(&request);
            let response = Response::from_data(reply.body)
                .with_status_code(reply.status_code)
                .with_header(content_type_header(reply.content_type));
            let _ = request.respond(response);
        }
        Ok(())
    }

    fn origin(&self) -> String {
        format!("http://{LOOPBACK_ADDRESS}:{}", self.port)
    }

    fn reply_to(&self, request: &Request) -> Reply {
        if !self.was_sent_by_this_site(request) {
            return Reply::refusal(403, "reeve answers only its own page on this machine");
        }
        let path = request.url().split('?').next().unwrap_or_default();
        let answered = match (request.method(), path) {
            (Method::Get, "/") => Ok(Reply::page(HTML_CONTENT_TYPE, SITE_PAGE)),
            (Method::Get, "/site.css") => Ok(Reply::page(STYLES_CONTENT_TYPE, SITE_STYLES)),
            (Method::Get, "/site.js") => Ok(Reply::page(SCRIPT_CONTENT_TYPE, SITE_SCRIPT)),
            (Method::Get, "/api/overview") => self
                .accounts()
                .and_then(|accounts| accounts.overview())
                .map(|overview| Reply::json(&overview)),
            (Method::Get, "/api/tokens-per-agent") => {
                self.tokens_per_agent_reply(chart_width_asked_in(request.url()))
            }
            (Method::Get, session_path) if session_path.starts_with(SESSION_ROUTE_PREFIX) => {
                self.session_reply(&session_path[SESSION_ROUTE_PREFIX.len()..])
            }
            (Method::Post, "/api/read-new-lines") => self.read_new_lines_reply(),
            _ => Ok(Reply::refusal(404, "reeve has no such page")),
        };
        answered.unwrap_or_else(|failure| Reply::refusal(500, &failure))
    }

    fn accounts(&self) -> Result<Accounts, String> {
        Accounts::open(self.database_path)
    }

    fn session_reply(&self, session_id: &str) -> Result<Reply, String> {
        Ok(match self.accounts()?.session(session_id)? {
            Some(session) => Reply::json(&session),
            None => Reply::refusal(404, "reeve holds no session with that id"),
        })
    }

    fn tokens_per_agent_reply(&self, chart_width: f64) -> Result<Reply, String> {
        let agent_runs = self.accounts()?.agent_runs()?;
        let chart = draw_tokens_per_agent(&agent_runs, chart_width, Audience::ThePage);
        Ok(Reply::json(&json!({
            "width": chart.width,
            "svg": chart.svg_for_the_page(),
            "sessions": chart.sessions.iter().map(|session| json!({
                "title": session.title,
                "tokens": session.tokens,
                "slot": session.slot,
            })).collect::<Vec<_>>(),
            "days": chart.days.iter().map(|day| json!({
                "day": format_day(day.day),
                "agents": day.agents.len(),
                "median_tokens": day.median_tokens,
            })).collect::<Vec<_>>(),
        })))
    }

    fn read_new_lines_reply(&self) -> Result<Reply, String> {
        let Some(_turn) = self.turn_to_write()? else {
            return Ok(Reply::json(&json!({
                "lines_added": 0,
                "files_with_new_lines": 0,
                "headline": "the farm reads new lines by itself",
            })));
        };
        let parse_run = read_new_transcript_lines(self.database, self.transcript_paths)?;
        Ok(Reply::json(&json!({
            "lines_added": parse_run.lines_added,
            "files_with_new_lines": parse_run.files_with_new_lines,
            "headline": parse_run.headline(),
        })))
    }

    fn turn_to_write(&self) -> Result<Option<WriteLock>, String> {
        WriteLock::take(self.database_path)
    }

    fn was_sent_by_this_site(&self, request: &Request) -> bool {
        let host_names_this_site = header_value(request, "Host").is_some_and(|host| {
            host == format!("{LOOPBACK_ADDRESS}:{}", self.port)
                || host == format!("localhost:{}", self.port)
        });
        let origin_is_this_site = header_value(request, "Origin").is_none_or(|origin| {
            origin == self.origin() || origin == format!("http://localhost:{}", self.port)
        });
        host_names_this_site && origin_is_this_site
    }
}

fn header_value<'request>(
    request: &'request Request,
    header_name: &'static str,
) -> Option<&'request str> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv(header_name))
        .map(|header| header.value.as_str())
}

fn content_type_header(content_type: &'static str) -> Header {
    Header::from_bytes("Content-Type", content_type)
        .unwrap_or_else(|()| unreachable!("a fixed content type is a valid header"))
}

fn chart_width_asked_in(url: &str) -> f64 {
    url.split_once('?')
        .into_iter()
        .flat_map(|(_, query)| query.split('&'))
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == "width")
        .and_then(|(_, width)| width.parse::<f64>().ok())
        .filter(|width| width.is_finite())
        .map_or(CHART_WIDTH_WHEN_NONE_IS_ASKED, |width| {
            width.clamp(NARROWEST_CHART, WIDEST_CHART)
        })
}
