# How reeve counts

## Where the tokens went

Every request sends the whole context again, so a piece of content costs tokens when it enters a context and at every later request until a compaction removes it. Reeve charges each request's prompt tokens to the pieces in the context at that moment, and each request's output tokens to what the model wrote, so every token of a session is counted once.

A piece is a tool result, a tool call the model wrote, model thinking, a model reply, a message to the agent, something the harness attached, a compaction summary, or what a context starts with before any of those.

The size of a piece is how much the context grew when it entered. What the model wrote enters at its exact output tokens. Pieces that enter in the same round share the rest of that round's growth by their estimated tokens, and pieces recorded before a context's first request are sized from the same estimate, so those two splits are estimates. A piece's estimated tokens are its pictures' tokens, counted from their pixels as below, plus its text bytes times the tokens per text byte the agent measured: over every round where something other than the model entered, the growth left once the pictures' tokens are taken out, over the text bytes that entered. A context uses the rounds up to its own end, so its split does not change after the compaction that ends it. A tool result read before reeve measured pictures has no picture measures, and its whole size in bytes, pictures included as base64 text, counts as text.

Bash is broken down by the programs its calls ran. Reeve reads each Bash command and names the program that starts each pipeline, with its subcommand for programs such as git and cargo, so `cd repo && git log | head` is `git log`. It follows a variable or shell function the same command defined, and leaves out words that run no program, such as `cd` and `export`. A call that ran several programs is split among them in proportion to what each returns when it runs alone in that session, so those figures are estimates.

The accounts are in tokens, split by input, cache write and cache read. The transcripts carry no prices, so a session's page prices each agent's requests from a table of list prices in `list_prices.rs`. A model is in that table only when its prices reproduce the harness's own cost figures: Opus 5.5 to the cent on every run of the board tests, and Sonnet 5.5 on 508 of 518 sessions that used no other model. An agent that used any other model shows no cost.

## What had been read before

Reeve compares the text of every tool result with everything read or written earlier in the same session, in time order across all its agents. Text that matches had been seen before, in one of four ways: another agent had read it, this agent had read it before a compaction removed it, it was still in this agent's context, or another agent wrote it during the session with Edit or Write.

Text matches by passage: a line together with the line before it, with line numbers and surrounding spaces removed. Matching single lines gives a slightly higher figure, and the page shows both. A result's tokens are split by the share of its text in each group.

Reeve also records the files each call read or changed: the path given to Read, Edit and Write, and the paths in Bash commands that print or search files, write through a redirect, or run `sed -i`, `cp`, `mv`, `rm`, `tee` or `touch`. Two limits follow from that. A change made by a script the agent ran is not seen. The same file in two checkouts is two paths. On Windows, `C:\code\a.rs`, `C:/code/a.rs` and Git Bash's `/c/code/a.rs` are one path, kept as `C:/code/a.rs`.

## The database

The database keeps every line of every transcript it reads, so it holds sessions whose transcripts the harness has deleted. Reeve never changes a transcript. The other tables are derived from the stored lines, and `reeve parse --rebuild` rebuilds them without the transcripts.

Keys, passwords and tokens in shapes reeve recognises are replaced with `[secret removed by reeve]` before a line is stored. A secret in any other shape is stored as it was written, so the database is as private as the transcripts are.

When the schema version changes, reeve rebuilds the derived tables from the stored lines in the same file. A database older than schema version 6 has no stored lines, so it is backed up as `reeve.sqlite.schema-vN` and a new one is created.

| Table | One row for each |
|---|---|
| `record` | line of a transcript, compressed. `record_json(record_id)` in a query gives its text |
| `message` | message, with its text and its author: `person`, `session` (the model in a main session), `launcher` (what a launched agent was told), `agent` (the model in a launched agent), `another session` or `harness` |
| `agent_run` | session or subagent, with who launched it, the main session it belongs to, its kind and title, the folders it is in, and its active minutes |
| `file_change` | file an edit changed, with the lines added and removed |
| `git_action` | commit, push, merge, rebase or pull request change |
| `ticket_action` | `gh issue` or `gh project` command that changed a ticket |
| `claude_folder` | Claude folder reeve reads |
| `session` | session, with its title and the harness's own cost and duration totals |
| `agent` | main thread or subagent, with the tool call that started a subagent |
| `request_attempt` | request sent to the model |
| `request` | request the model answered, with its token counts |
| `tool_call` | tool call, with when it was called, when its result came back, how big its result was, and the request that first read the result |
| `bash_program` | program a Bash call ran, with its subcommand |
| `file_touch` | file a tool call read or changed |
| `result_reread` | tool result, with how much of its text had been seen before and where |
| `prompt` | message sent to an agent that is not a tool result |
| `attachment` | thing the harness attached to a context |
| `compaction` | compaction, with the tokens before and after |
| `context_piece` | piece of content in a context, with its size and how many requests it stayed for |
| `context_piece_spend` | piece and model, with the prompt tokens charged to it |
| `attribution_check` | agent, with its token totals beside what was charged to pieces |
| `transcript_file` | transcript file, with how far it has been read |
| `record_type_count` | record type in a file, with how reeve handled it |
| `attribution_checkpoint` | agent with a compaction, with its totals up to its last compaction |
| `seen_text` | line of text, or line with the one before it, that an agent read or wrote, as a digest |
| `active_minute` | minute in which an agent wrote a line |

After new lines, reeve works out an agent's tokens from its last compaction on, and compares only the tool results it has not compared yet, in the order it reads them. A line that turns up before the last compaction makes it work the agent out from the start. `pending_agent_run`, `pending_attribution` and `pending_launch_link` list pending work.

`message_search` is a full-text index of the messages. `tool_result(tool_call_id)` in a query gives the text a tool returned. These two questions list every agent under a session, and search what was said:

```sql
SELECT agent_id, kind, title, active_minutes FROM agent_run WHERE main_session = 'SESSION' ORDER BY first_ms;

SELECT author, text FROM message_search
JOIN message ON message.message_row_id = message_search.rowid
WHERE message_search MATCH 'scrolling';
```

An active minute is a minute in which the agent wrote at least one line.

Times are milliseconds since 1970 in UTC.

A tool result's size is kept three ways. `result_json_bytes` is the whole result as the transcript holds it, so a picture counts as its base64 text. `result_text_bytes` is the result without its pictures. `result_image_count` is how many pictures it holds, and `result_image_tokens` is what they cost, read from each picture's width and height in its header (PNG, JPEG, GIF or WebP): a picture is scaled down to fit a long edge of 1568 pixels and about 1.15 megapixels, then costs its width times its height over 750 tokens, rounded up. A picture whose size cannot be read is counted but adds no tokens, and `result_image_tokens` is empty when no picture in the result could be sized. A database that gained these columns in place leaves them empty on the tool calls it held before, meaning not measured, and fills them for every tool call read after. A session's table of tools shows each tool's results as text bytes, with how many pictures they held and their tokens beside it, and shows the whole size in bytes instead when any of that tool's results in the session was not measured.

## Charkol's tasks

Charkol Dev records its agents' tasks in its log, in the run files under `~/Library/Application Support/com.coconutestates.Charkol.dev/logs` on a Mac and `%LOCALAPPDATA%\com.coconutestates.Charkol.dev\logs` on Windows. It writes them when it is opened with `open -a "Charkol Dev" --env CHARKOL_LOG=agent_tasks`, or with `CHARKOL_LOG=1`, which writes every line. Each parse reads the four task lines from every run file in that folder: `agent_task_turn`, `agent_task_finished`, `agent_task_reverted` and `agent_task_reapplied`.

A run file is read from where the last parse of it stopped, kept in `charkol_run_file` as the bytes and lines read. Only lines that end in a line end are read; a line still being written waits for the next parse. Each row is kept once, by its run and its line number in that run, so reading a line again adds nothing. A task line that cannot be read is skipped and counted in the parse report. Times come only from the line's own `sent_ms`, `ended_ms` and `at_ms` fields.

Charkol keeps its newest 30 runs and deletes older ones, lab runs included. Lines written to a run after the last parse and before it was deleted are lost, so parse at least once a day while the split is measured. The parse report names each run file that is gone since the last parse.

| Table | One row for each |
|---|---|
| `charkol_task_turn` | turn of a task: its agent, provider, side of the split (`on`, `off`, or empty outside it), Claude session, when it was sent and ended, whether the order reached the agent, and the compactions its warm process had seen |
| `charkol_task_finish` | time a task finished, with the kind of agent that took it (`army`, `built_in`, `outside`, or `none` when no agent took it), its status and why it failed |
| `charkol_task_change` | revert or reapply of a task's work |

A turn's requests are the requests of its Claude session whose first entry falls between the time the turn was sent and the time it ended, subagents' requests included. The view `charkol_task_request` holds each of them beside its turn, and the view `charkol_task_tool_call` holds the tool calls those requests made. The tokens of each side:

```sql
SELECT side, COUNT(DISTINCT task_id) AS tasks,
       SUM(input_tokens + cache_write_tokens + cache_read_tokens + output_tokens) AS tokens
FROM charkol_task_request
WHERE reached = 1
GROUP BY side;
```

Compactions are counted from the transcripts, in `compaction`, not from Charkol's lines. A task's tokens leave out the requests that write compaction summaries.

The site's table groups tasks by the side their turns ran on. A task whose turns ran on both sides gets its own row, a task no side applies to is grouped as outside when an outside agent finished it and as no side otherwise. Done, failed and cancelled come from a task's last finish line, and reverted counts tasks whose last change was a revert. A turn whose order never reached its agent counts toward outcomes but adds no tokens.

`reeve parse --rebuild` leaves the Charkol tables as they are, since the run files they came from may be gone.

## What a parse reports

After the row counts, a parse lists anything it could not account for: lines it could not read, record types it does not recognise, tool results with no tool call, and requests that appear in more than one transcript file.
