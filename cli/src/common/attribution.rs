use std::collections::HashMap;

use rusqlite::{params, Connection};

use crate::common::store::Store;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PieceKind {
    StartOfContext,
    ToolResult,
    ToolInput,
    ModelText,
    ModelThinking,
    Prompt,
    CompactionSummary,
    Attachment,
    NotRecorded,
}

impl PieceKind {
    fn stored_name(self) -> &'static str {
        match self {
            PieceKind::StartOfContext => "start of context",
            PieceKind::ToolResult => "tool result",
            PieceKind::ToolInput => "tool input",
            PieceKind::ModelText => "model text",
            PieceKind::ModelThinking => "model thinking",
            PieceKind::Prompt => "prompt",
            PieceKind::CompactionSummary => "compaction summary",
            PieceKind::Attachment => "attachment",
            PieceKind::NotRecorded => "not recorded",
        }
    }

    fn is_written_by_the_model(self) -> bool {
        matches!(
            self,
            PieceKind::ToolInput | PieceKind::ModelText | PieceKind::ModelThinking
        )
    }
}

#[derive(Clone)]
struct RequestFacts {
    message_id: String,
    model: String,
    input_tokens: f64,
    cache_write_tokens: f64,
    cache_write_1h_tokens: f64,
    cache_read_tokens: f64,
    output_tokens: f64,
    thinking_tokens: f64,
    text_json_bytes: f64,
    thinking_json_bytes: f64,
}

impl RequestFacts {
    fn context_tokens(&self) -> f64 {
        self.input_tokens + self.cache_write_tokens + self.cache_read_tokens
    }
}

#[derive(Clone)]
struct ToolCallFacts {
    tool_call_id: String,
    tool_name: String,
    input_json_bytes: f64,
    result_text_bytes: f64,
    result_image_tokens: f64,
    result_read_by_request: Option<usize>,
}

#[derive(Clone)]
enum Event {
    Request(usize),
    ToolResult(usize),
    Prompt {
        content_json_bytes: f64,
        is_meta: bool,
        is_compact_summary: bool,
    },
    Attachment {
        attachment_kind: String,
        rendered_json_bytes: f64,
    },
    Compaction,
}

#[derive(Clone, Copy, Default)]
struct PromptSpend {
    input_tokens: f64,
    cache_write_5m_tokens: f64,
    cache_write_1h_tokens: f64,
    cache_read_tokens: f64,
}

impl PromptSpend {
    fn total(&self) -> f64 {
        self.input_tokens
            + self.cache_write_5m_tokens
            + self.cache_write_1h_tokens
            + self.cache_read_tokens
    }

    fn add_share(&mut self, whole: &PromptSpend, share: f64) {
        self.input_tokens += whole.input_tokens * share;
        self.cache_write_5m_tokens += whole.cache_write_5m_tokens * share;
        self.cache_write_1h_tokens += whole.cache_write_1h_tokens * share;
        self.cache_read_tokens += whole.cache_read_tokens * share;
    }
}

#[derive(Clone)]
struct Piece {
    kind: PieceKind,
    detail: Option<String>,
    tool_call: Option<usize>,
    entered_with_request: Option<usize>,
    context_number: u32,
    text_bytes: f64,
    image_tokens: f64,
    entered_tokens: f64,
    output_tokens: f64,
    requests_carried: u32,
    spend_by_model: Vec<(usize, PromptSpend)>,
}

#[derive(Clone)]
struct LivePiece {
    piece: usize,
    tokens: f64,
}

#[derive(Clone, Default)]
struct AgentAttribution {
    requests: Vec<RequestFacts>,
    tool_calls: Vec<ToolCallFacts>,
    tool_calls_of_request: HashMap<String, Vec<usize>>,
    models: Vec<String>,
    pieces: Vec<Piece>,
    live: Vec<LivePiece>,
    waiting_to_enter: Vec<usize>,
    last_request: Option<usize>,
    a_compaction_came_since_the_last_request: bool,
    context_number: u32,
    shrinks_without_a_compaction: u32,
    growths_with_nothing_recorded: u32,
    recorded_members_of_each_start: Vec<(usize, usize)>,
    measured_text_tokens_from_outside_the_model: f64,
    measured_text_bytes_from_outside_the_model: f64,
    text_tokens_per_byte: f64,
}

pub fn attribute_agent(store: &Store, session_id: &str, agent_id: &str) -> Result<(), String> {
    let connection = store.connection();
    let mut attribution = AgentAttribution::default();
    let events = attribution.load(connection, agent_id)?;
    let mut measuring_text_tokens_per_byte = attribution.clone();
    for event in events.iter().cloned() {
        measuring_text_tokens_per_byte.take(event);
    }
    attribution.text_tokens_per_byte =
        measuring_text_tokens_per_byte.measured_text_tokens_per_byte();
    for event in events {
        attribution.take(event);
    }
    attribution.split_each_start_among_its_recorded_members();
    store.begin()?;
    match attribution.write(connection, session_id, agent_id) {
        Ok(()) => store.commit(),
        Err(store_failure) => {
            store.roll_back();
            Err(store_failure)
        }
    }
}

impl AgentAttribution {
    fn load(&mut self, connection: &Connection, agent_id: &str) -> Result<Vec<Event>, String> {
        let mut events_by_byte: Vec<(i64, u8, Event)> = Vec::new();
        let mut statement = connection
            .prepare_cached(
                "SELECT message_id, COALESCE(model, ''), input_tokens, cache_write_tokens, cache_write_1h_tokens,
                        cache_read_tokens, output_tokens, thinking_tokens, text_json_bytes, thinking_json_bytes,
                        first_entry_byte_offset
                 FROM request WHERE agent_id = ?1",
            )
            .map_err(describe_failure)?;
        let mut rows = statement
            .query(params![agent_id])
            .map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            let byte_offset: i64 = row.get(10).map_err(describe_failure)?;
            self.requests.push(RequestFacts {
                message_id: row.get(0).map_err(describe_failure)?,
                model: row.get(1).map_err(describe_failure)?,
                input_tokens: row.get(2).map_err(describe_failure)?,
                cache_write_tokens: row.get(3).map_err(describe_failure)?,
                cache_write_1h_tokens: row.get(4).map_err(describe_failure)?,
                cache_read_tokens: row.get(5).map_err(describe_failure)?,
                output_tokens: row.get(6).map_err(describe_failure)?,
                thinking_tokens: row.get(7).map_err(describe_failure)?,
                text_json_bytes: row.get(8).map_err(describe_failure)?,
                thinking_json_bytes: row.get(9).map_err(describe_failure)?,
            });
            events_by_byte.push((byte_offset, 0, Event::Request(self.requests.len() - 1)));
        }
        let mut statement = connection
            .prepare_cached(
                "SELECT tool_call_id, message_id, tool_name, input_json_bytes,
                        CASE WHEN result_image_tokens IS NULL THEN COALESCE(result_json_bytes, 0) ELSE result_text_bytes END,
                        COALESCE(result_image_tokens, 0), result_byte_offset
                 FROM tool_call WHERE agent_id = ?1 ORDER BY call_byte_offset",
            )
            .map_err(describe_failure)?;
        let mut rows = statement
            .query(params![agent_id])
            .map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            let message_id: String = row.get(1).map_err(describe_failure)?;
            let result_byte_offset: Option<i64> = row.get(6).map_err(describe_failure)?;
            self.tool_calls.push(ToolCallFacts {
                tool_call_id: row.get(0).map_err(describe_failure)?,
                tool_name: row.get(2).map_err(describe_failure)?,
                input_json_bytes: row.get(3).map_err(describe_failure)?,
                result_text_bytes: row.get(4).map_err(describe_failure)?,
                result_image_tokens: row.get(5).map_err(describe_failure)?,
                result_read_by_request: None,
            });
            let tool_call = self.tool_calls.len() - 1;
            self.tool_calls_of_request
                .entry(message_id)
                .or_default()
                .push(tool_call);
            if let Some(result_byte_offset) = result_byte_offset {
                events_by_byte.push((result_byte_offset, 1, Event::ToolResult(tool_call)));
            }
        }
        let mut statement = connection
            .prepare_cached(
                "SELECT byte_offset, content_json_bytes, is_meta, is_compact_summary FROM prompt WHERE agent_id = ?1",
            )
            .map_err(describe_failure)?;
        let mut rows = statement
            .query(params![agent_id])
            .map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            events_by_byte.push((
                row.get(0).map_err(describe_failure)?,
                1,
                Event::Prompt {
                    content_json_bytes: row.get(1).map_err(describe_failure)?,
                    is_meta: row.get(2).map_err(describe_failure)?,
                    is_compact_summary: row.get(3).map_err(describe_failure)?,
                },
            ));
        }
        let mut statement = connection
            .prepare_cached(
                "SELECT byte_offset, attachment_kind, rendered_json_bytes FROM attachment WHERE agent_id = ?1",
            )
            .map_err(describe_failure)?;
        let mut rows = statement
            .query(params![agent_id])
            .map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            events_by_byte.push((
                row.get(0).map_err(describe_failure)?,
                1,
                Event::Attachment {
                    attachment_kind: row.get(1).map_err(describe_failure)?,
                    rendered_json_bytes: row.get(2).map_err(describe_failure)?,
                },
            ));
        }
        let mut statement = connection
            .prepare_cached("SELECT byte_offset FROM compaction WHERE agent_id = ?1")
            .map_err(describe_failure)?;
        let mut rows = statement
            .query(params![agent_id])
            .map_err(describe_failure)?;
        while let Some(row) = rows.next().map_err(describe_failure)? {
            events_by_byte.push((row.get(0).map_err(describe_failure)?, 1, Event::Compaction));
        }
        events_by_byte.sort_by_key(|(byte_offset, order_within_a_line, _)| {
            (*byte_offset, *order_within_a_line)
        });
        Ok(events_by_byte
            .into_iter()
            .map(|(_, _, event)| event)
            .collect())
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Request(request) => self.take_request(request),
            Event::ToolResult(tool_call) => {
                let result = &self.tool_calls[tool_call];
                let (text_bytes, image_tokens) =
                    (result.result_text_bytes, result.result_image_tokens);
                let piece =
                    self.add_piece(PieceKind::ToolResult, None, Some(tool_call), text_bytes);
                self.pieces[piece].image_tokens = image_tokens;
                self.waiting_to_enter.push(piece);
            }
            Event::Prompt {
                content_json_bytes,
                is_meta,
                is_compact_summary,
            } => {
                let kind = if is_compact_summary {
                    PieceKind::CompactionSummary
                } else {
                    PieceKind::Prompt
                };
                let detail = is_meta.then(|| "sent by the harness".to_owned());
                self.add_waiting_piece(kind, detail, None, content_json_bytes);
            }
            Event::Attachment {
                attachment_kind,
                rendered_json_bytes,
            } => self.add_waiting_piece(
                PieceKind::Attachment,
                Some(attachment_kind),
                None,
                rendered_json_bytes,
            ),
            Event::Compaction => {
                self.a_compaction_came_since_the_last_request = true;
                self.waiting_to_enter.clear();
            }
        }
    }

    fn add_piece(
        &mut self,
        kind: PieceKind,
        detail: Option<String>,
        tool_call: Option<usize>,
        text_bytes: f64,
    ) -> usize {
        self.pieces.push(Piece {
            kind,
            detail,
            tool_call,
            entered_with_request: None,
            context_number: self.context_number,
            text_bytes,
            image_tokens: 0.0,
            entered_tokens: 0.0,
            output_tokens: 0.0,
            requests_carried: 0,
            spend_by_model: Vec::new(),
        });
        self.pieces.len() - 1
    }

    fn add_waiting_piece(
        &mut self,
        kind: PieceKind,
        detail: Option<String>,
        tool_call: Option<usize>,
        text_bytes: f64,
    ) {
        let piece = self.add_piece(kind, detail, tool_call, text_bytes);
        self.waiting_to_enter.push(piece);
    }

    fn estimated_tokens(&self, piece: usize) -> f64 {
        self.pieces[piece].image_tokens + self.pieces[piece].text_bytes * self.text_tokens_per_byte
    }

    fn measured_text_tokens_per_byte(&self) -> f64 {
        if self.measured_text_bytes_from_outside_the_model > 0.0 {
            self.measured_text_tokens_from_outside_the_model
                / self.measured_text_bytes_from_outside_the_model
        } else {
            0.0
        }
    }

    fn take_request(&mut self, request: usize) {
        let context_tokens = self.requests[request].context_tokens();
        let previous_context_tokens = self
            .last_request
            .filter(|_| !self.a_compaction_came_since_the_last_request)
            .map(|last_request| self.requests[last_request].context_tokens());
        let first_new_live_piece = match previous_context_tokens {
            None => {
                self.live.clear();
                self.context_number += 1;
                let start = self.add_piece(PieceKind::StartOfContext, None, None, 0.0);
                self.enter(start, request, context_tokens);
                for &waiting_piece in &self.waiting_to_enter {
                    if !self.pieces[waiting_piece].kind.is_written_by_the_model() {
                        self.pieces[waiting_piece].context_number = self.context_number;
                        self.pieces[waiting_piece].entered_with_request = Some(request);
                        self.recorded_members_of_each_start
                            .push((start, waiting_piece));
                    }
                }
                0
            }
            Some(previous_context_tokens) if context_tokens < previous_context_tokens => {
                self.shrinks_without_a_compaction += 1;
                let kept_share = context_tokens / previous_context_tokens;
                for live_piece in &mut self.live {
                    live_piece.tokens *= kept_share;
                }
                self.live.len()
            }
            Some(previous_context_tokens) => {
                let first_new_live_piece = self.live.len();
                self.enter_the_waiting_pieces(request, context_tokens - previous_context_tokens);
                first_new_live_piece
            }
        };
        if previous_context_tokens.is_some() {
            for &piece in &self.waiting_to_enter {
                if let Some(tool_call) = self.pieces[piece]
                    .tool_call
                    .filter(|_| self.pieces[piece].kind == PieceKind::ToolResult)
                {
                    self.tool_calls[tool_call].result_read_by_request = Some(request);
                }
            }
        }
        self.waiting_to_enter.clear();
        self.a_compaction_came_since_the_last_request = false;
        self.charge_the_prompt(request, first_new_live_piece);
        self.add_what_the_model_wrote(request);
        self.last_request = Some(request);
    }

    fn enter(&mut self, piece: usize, request: usize, tokens: f64) {
        self.pieces[piece].entered_tokens = tokens;
        self.pieces[piece].entered_with_request = Some(request);
        self.pieces[piece].context_number = self.context_number;
        if tokens > 0.0 {
            self.live.push(LivePiece { piece, tokens });
        }
    }

    fn enter_the_waiting_pieces(&mut self, request: usize, growth_tokens: f64) {
        let waiting_to_enter = self.waiting_to_enter.clone();
        let written_by_the_model_tokens: f64 = waiting_to_enter
            .iter()
            .filter(|&&piece| self.pieces[piece].kind.is_written_by_the_model())
            .map(|&piece| self.pieces[piece].output_tokens)
            .sum();
        let share_of_model_writing_that_fits = if written_by_the_model_tokens > growth_tokens {
            growth_tokens / written_by_the_model_tokens
        } else {
            1.0
        };
        let tokens_from_outside_the_model = (growth_tokens - written_by_the_model_tokens).max(0.0);
        let from_outside_the_model: Vec<usize> = waiting_to_enter
            .iter()
            .copied()
            .filter(|&piece| !self.pieces[piece].kind.is_written_by_the_model())
            .collect();
        let text_bytes_from_outside_the_model: f64 = from_outside_the_model
            .iter()
            .map(|&piece| self.pieces[piece].text_bytes)
            .sum();
        let image_tokens_from_outside_the_model: f64 = from_outside_the_model
            .iter()
            .map(|&piece| self.pieces[piece].image_tokens)
            .sum();
        if text_bytes_from_outside_the_model > 0.0 {
            self.measured_text_tokens_from_outside_the_model +=
                (tokens_from_outside_the_model - image_tokens_from_outside_the_model).max(0.0);
            self.measured_text_bytes_from_outside_the_model += text_bytes_from_outside_the_model;
        }
        let estimated_tokens_from_outside_the_model: f64 = from_outside_the_model
            .iter()
            .map(|&piece| self.estimated_tokens(piece))
            .sum();
        for &piece in &waiting_to_enter {
            let tokens = if self.pieces[piece].kind.is_written_by_the_model() {
                self.pieces[piece].output_tokens * share_of_model_writing_that_fits
            } else if estimated_tokens_from_outside_the_model > 0.0 {
                tokens_from_outside_the_model * self.estimated_tokens(piece)
                    / estimated_tokens_from_outside_the_model
            } else {
                0.0
            };
            self.enter(piece, request, tokens);
        }
        if estimated_tokens_from_outside_the_model <= 0.0 && tokens_from_outside_the_model > 0.0 {
            self.growths_with_nothing_recorded += 1;
            let not_recorded = self.add_piece(PieceKind::NotRecorded, None, None, 0.0);
            self.enter(not_recorded, request, tokens_from_outside_the_model);
        }
    }

    fn charge_the_prompt(&mut self, request: usize, first_new_live_piece: usize) {
        let facts = &self.requests[request];
        let model = match self.models.iter().position(|model| *model == facts.model) {
            Some(model) => model,
            None => {
                self.models.push(facts.model.clone());
                self.models.len() - 1
            }
        };
        let facts = &self.requests[request];
        let cache_write_1h_tokens = facts.cache_write_1h_tokens.min(facts.cache_write_tokens);
        let not_read_from_cache = PromptSpend {
            input_tokens: facts.input_tokens,
            cache_write_5m_tokens: facts.cache_write_tokens - cache_write_1h_tokens,
            cache_write_1h_tokens,
            cache_read_tokens: 0.0,
        };
        let read_from_cache = PromptSpend {
            cache_read_tokens: facts.cache_read_tokens,
            ..PromptSpend::default()
        };
        let new_tokens: f64 = self.live[first_new_live_piece..]
            .iter()
            .map(|live_piece| live_piece.tokens)
            .sum();
        let old_tokens: f64 = self.live[..first_new_live_piece]
            .iter()
            .map(|live_piece| live_piece.tokens)
            .sum();
        let fresh_tokens = not_read_from_cache.total();
        let share_of_fresh_for_new = if fresh_tokens > 0.0 {
            (new_tokens / fresh_tokens).min(1.0)
        } else {
            0.0
        };
        let cached_tokens_for_new = (new_tokens - fresh_tokens).max(0.0);
        let share_of_cached_for_new = if facts.cache_read_tokens > 0.0 {
            (cached_tokens_for_new / facts.cache_read_tokens).min(1.0)
        } else {
            0.0
        };
        for (live_position, live_piece) in self.live.iter().enumerate() {
            let is_new = live_position >= first_new_live_piece;
            let (group_tokens, share_of_fresh, share_of_cached) = if is_new {
                (new_tokens, share_of_fresh_for_new, share_of_cached_for_new)
            } else {
                (
                    old_tokens,
                    1.0 - share_of_fresh_for_new,
                    1.0 - share_of_cached_for_new,
                )
            };
            if group_tokens <= 0.0 {
                continue;
            }
            let share_of_group = live_piece.tokens / group_tokens;
            let piece = &mut self.pieces[live_piece.piece];
            piece.requests_carried += 1;
            let spend = match piece
                .spend_by_model
                .iter_mut()
                .find(|(spend_model, _)| *spend_model == model)
            {
                Some((_, spend)) => spend,
                None => {
                    piece.spend_by_model.push((model, PromptSpend::default()));
                    &mut piece
                        .spend_by_model
                        .last_mut()
                        .unwrap_or_else(|| unreachable!("a spend was just pushed"))
                        .1
                }
            };
            spend.add_share(&not_read_from_cache, share_of_fresh * share_of_group);
            spend.add_share(&read_from_cache, share_of_cached * share_of_group);
        }
    }

    fn add_what_the_model_wrote(&mut self, request: usize) {
        let facts = &self.requests[request];
        let thinking_tokens = facts.thinking_tokens.min(facts.output_tokens);
        let writing_tokens = facts.output_tokens - thinking_tokens;
        let text_json_bytes = facts.text_json_bytes;
        let thinking_json_bytes = facts.thinking_json_bytes;
        let tool_calls = self
            .tool_calls_of_request
            .get(&facts.message_id)
            .cloned()
            .unwrap_or_default();
        let writing_json_bytes = text_json_bytes
            + tool_calls
                .iter()
                .map(|&tool_call| self.tool_calls[tool_call].input_json_bytes)
                .sum::<f64>();
        let nothing_but_thinking_was_recorded = writing_json_bytes <= 0.0;
        if thinking_tokens > 0.0 || nothing_but_thinking_was_recorded {
            let thinking =
                self.add_piece(PieceKind::ModelThinking, None, None, thinking_json_bytes);
            self.pieces[thinking].output_tokens = if nothing_but_thinking_was_recorded {
                thinking_tokens + writing_tokens
            } else {
                thinking_tokens
            };
            self.waiting_to_enter.push(thinking);
        }
        if nothing_but_thinking_was_recorded {
            return;
        }
        if text_json_bytes > 0.0 {
            let text = self.add_piece(PieceKind::ModelText, None, None, text_json_bytes);
            self.pieces[text].output_tokens = writing_tokens * text_json_bytes / writing_json_bytes;
            self.waiting_to_enter.push(text);
        }
        for tool_call in tool_calls {
            let input_json_bytes = self.tool_calls[tool_call].input_json_bytes;
            let tool_input = self.add_piece(
                PieceKind::ToolInput,
                None,
                Some(tool_call),
                input_json_bytes,
            );
            self.pieces[tool_input].output_tokens =
                writing_tokens * input_json_bytes / writing_json_bytes;
            self.waiting_to_enter.push(tool_input);
        }
    }

    fn split_each_start_among_its_recorded_members(&mut self) {
        let mut estimated_member_tokens_of_start: HashMap<usize, f64> = HashMap::new();
        for &(start, member) in &self.recorded_members_of_each_start {
            *estimated_member_tokens_of_start.entry(start).or_default() +=
                self.estimated_tokens(member);
        }
        let mut share_left_to_the_start: HashMap<usize, f64> = HashMap::new();
        for &(start, member) in &self.recorded_members_of_each_start {
            let start_tokens = self.pieces[start].entered_tokens;
            let estimated_member_tokens = estimated_member_tokens_of_start[&start];
            if start_tokens <= 0.0 || estimated_member_tokens <= 0.0 {
                continue;
            }
            let share_that_fits = (start_tokens / estimated_member_tokens).min(1.0);
            let member_tokens = self.estimated_tokens(member) * share_that_fits;
            let member_share = member_tokens / start_tokens;
            let member_spend: Vec<(usize, PromptSpend)> = self.pieces[start]
                .spend_by_model
                .iter()
                .map(|(model, start_spend)| {
                    let mut spend = PromptSpend::default();
                    spend.add_share(start_spend, member_share);
                    (*model, spend)
                })
                .collect();
            let requests_carried = self.pieces[start].requests_carried;
            let member_piece = &mut self.pieces[member];
            member_piece.entered_tokens = member_tokens;
            member_piece.requests_carried = requests_carried;
            member_piece.spend_by_model = member_spend;
            *share_left_to_the_start.entry(start).or_insert(1.0) -= member_share;
        }
        for (start, share_left) in share_left_to_the_start {
            let share_left = share_left.max(0.0);
            let start_piece = &mut self.pieces[start];
            start_piece.entered_tokens *= share_left;
            for (_, spend) in &mut start_piece.spend_by_model {
                let whole = *spend;
                *spend = PromptSpend::default();
                spend.add_share(&whole, share_left);
            }
        }
    }

    fn write(
        &self,
        connection: &Connection,
        session_id: &str,
        agent_id: &str,
    ) -> Result<(), String> {
        for cleared_table in ["context_piece", "context_piece_spend", "attribution_check"] {
            connection
                .execute(
                    &format!("DELETE FROM {cleared_table} WHERE agent_id = ?1"),
                    params![agent_id],
                )
                .map_err(describe_failure)?;
        }
        connection
            .execute(
                "UPDATE tool_call SET result_read_by_message_id = NULL WHERE agent_id = ?1 AND result_read_by_message_id IS NOT NULL",
                params![agent_id],
            )
            .map_err(describe_failure)?;
        let mut insert_piece = connection
            .prepare_cached(
                "INSERT INTO context_piece (session_id, agent_id, kind, detail, tool_call_id, tool_name,
                 entered_with_message_id, context_number, entered_tokens, output_tokens, carried_tokens, requests_carried)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )
            .map_err(describe_failure)?;
        let mut insert_spend = connection
            .prepare_cached(
                "INSERT INTO context_piece_spend (context_piece_id, agent_id, model, input_tokens,
                 cache_write_5m_tokens, cache_write_1h_tokens, cache_read_tokens)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(describe_failure)?;
        let mut attributed_prompt_tokens = 0.0;
        let mut attributed_output_tokens = 0.0;
        for piece in &self.pieces {
            let carried_tokens: f64 = piece
                .spend_by_model
                .iter()
                .map(|(_, spend)| spend.total())
                .sum();
            attributed_prompt_tokens += carried_tokens;
            attributed_output_tokens += piece.output_tokens;
            if carried_tokens <= 0.0 && piece.output_tokens <= 0.0 {
                continue;
            }
            let tool_call = piece.tool_call.map(|tool_call| &self.tool_calls[tool_call]);
            insert_piece
                .execute(params![
                    session_id,
                    agent_id,
                    piece.kind.stored_name(),
                    piece.detail,
                    tool_call.map(|tool_call| tool_call.tool_call_id.as_str()),
                    tool_call.map(|tool_call| tool_call.tool_name.as_str()),
                    piece
                        .entered_with_request
                        .map(|request| self.requests[request].message_id.as_str()),
                    piece.context_number,
                    piece.entered_tokens,
                    piece.output_tokens,
                    carried_tokens,
                    piece.requests_carried
                ])
                .map_err(describe_failure)?;
            let context_piece_id = connection.last_insert_rowid();
            for (model, spend) in &piece.spend_by_model {
                insert_spend
                    .execute(params![
                        context_piece_id,
                        agent_id,
                        self.models[*model],
                        spend.input_tokens,
                        spend.cache_write_5m_tokens,
                        spend.cache_write_1h_tokens,
                        spend.cache_read_tokens
                    ])
                    .map_err(describe_failure)?;
            }
        }
        let mut mark_reader = connection
            .prepare_cached(
                "UPDATE tool_call SET result_read_by_message_id = ?2 WHERE tool_call_id = ?1",
            )
            .map_err(describe_failure)?;
        for tool_call in &self.tool_calls {
            if let Some(reading_request) = tool_call.result_read_by_request {
                mark_reader
                    .execute(params![
                        tool_call.tool_call_id,
                        self.requests[reading_request].message_id
                    ])
                    .map_err(describe_failure)?;
            }
        }
        connection
            .execute(
                "INSERT INTO attribution_check (agent_id, session_id, requests, prompt_tokens, attributed_prompt_tokens,
                 output_tokens, attributed_output_tokens, contexts, shrinks_without_a_compaction, growths_with_nothing_recorded)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    agent_id,
                    session_id,
                    self.requests.len() as i64,
                    self.requests.iter().map(RequestFacts::context_tokens).sum::<f64>(),
                    attributed_prompt_tokens,
                    self.requests.iter().map(|request| request.output_tokens).sum::<f64>(),
                    attributed_output_tokens,
                    self.context_number,
                    self.shrinks_without_a_compaction,
                    self.growths_with_nothing_recorded
                ],
            )
            .map_err(describe_failure)?;
        Ok(())
    }
}

fn describe_failure(error: rusqlite::Error) -> String {
    format!("the store failed while working out what each piece of context cost: {error}")
}
