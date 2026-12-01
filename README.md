# reeve

Reeve accounts for where the time and tokens of agent sessions went. It reads Claude Code session transcripts and keeps what it finds in its own SQLite file, so the spend can be queried, charted and searched for patterns.

A reeve was the manor official who kept the accounts and answered for them at the yearly audit.

## Use

```
make build
target/release/reeve parse
```

`reeve parse` reads every transcript under `~/.claude/projects` into `~/.reeve/reeve.sqlite`. Name a session's `.jsonl` file to read that session and its subagents only, or a folder to read everything under it.

A second `reeve parse` reads only the lines added since the first. `reeve parse --rebuild` deletes the store and reads everything again.

`--store FILE` keeps the store somewhere else.

```
target/release/reeve serve
```

`reeve serve` reads the new transcript lines, then shows the accounts as a website at `http://127.0.0.1:7333`. It answers only this machine. `--port` picks another port.

The first page lists every session with its requests, tokens and cost at API prices. A session's page shows where the tokens went, what was read and how much of it had been read before, which agent spent what, how large the main thread's context was at each request, tokens per day, where the time went, and every tool it called. The button in the header reads whatever the transcripts have gained since the page loaded.

## Where the tokens went

Every request sends the whole context again, so a piece of content costs tokens when it enters a context and at every later request until a compaction removes it. Reeve charges each request's prompt tokens to the pieces in the context at that moment, and each request's output tokens to what the model wrote, so every token of a session is counted once.

A piece is a tool result, a tool call the model wrote, model thinking, a model reply, a message to the agent, something the harness attached, a compaction summary, or what a context starts with before any of those.

The size of a piece is how much the context grew when it entered. What the model wrote enters at its exact output tokens. Pieces that enter in the same round share the rest of that round's growth by their size in bytes, and pieces recorded before a context's first request are sized from the tokens per byte the agent measured elsewhere, so those two splits are estimates.

Bash is broken down by the programs its calls ran. Reeve reads each Bash command and names the program that starts each pipeline, with its subcommand for programs such as git and cargo, so `cd repo && git log | head` is `git log`. It follows a variable or shell function the same command defined, and leaves out words that run no program, such as `cd` and `export`. A call that ran several programs is split among them in proportion to what each returns when it runs alone in that session, so those figures are estimates.

The accounts are in tokens, split by input, cache write and cache read. The transcripts carry no prices.

## What had been read before

Reeve compares the text of every tool result with everything read or written earlier in the same session, in time order across all its agents. Text that matches had been seen before, in one of four ways: another agent had read it, this agent had read it before a compaction removed it, it was still in this agent's context, or another agent wrote it during the session with Edit or Write.

Text matches by passage: a line together with the line before it, with line numbers and surrounding spaces removed. Matching single lines gives a slightly higher figure, and the page shows both. A result's tokens are split by the share of its text in each group.

Reeve also records the files each call read or changed: the path given to Read, Edit and Write, and the paths in Bash commands that print or search files, write through a redirect, or run `sed -i`, `cp`, `mv`, `rm`, `tee` or `touch`. Two limits follow from that. A change made by a script the agent ran is not seen. The same file in two checkouts is two paths.

## The board

An experiment in passing what one agent learned to the next.

```
target/release/reeve board fill --session SESSION.jsonl --finished-before 2026-11-27T17:49:22.148Z --board board.json
```

`board fill` reads the final report of every subagent of that session that finished before the time given. Each part of a report that cites a file and line becomes one finding.

```
target/release/reeve board tools --root CODE_FOLDER --board board.json
```

`board tools` is an MCP server on standard input and output. It gives an agent four tools: `search`, `outline`, `read`, and `findings`, which returns earlier findings with the text their cited lines hold now. Without `--board` there is no `findings` tool. `--describe` prints what was opened and stops.

One test on 2026-12-01 replayed a read-only agent three ways. The stock tools used 7.35M tokens, these tools with findings 7.08M, and these tools without findings 13.35M. Two runs with the stock tools differed by more than that, so the test showed no saving.

## What the store holds

The transcripts stay the source of truth and reeve never changes them. The store is a copy that can be deleted and rebuilt at any time.

| Table | One row for each |
|---|---|
| `session` | session, with its title and the harness's own cost and duration totals |
| `agent` | main thread or subagent, with the tool call that started a subagent |
| `request_attempt` | request sent to the model |
| `request` | request the model answered, with its token counts |
| `tool_call` | tool call, with when it was called, when its result came back, and the request that first read the result |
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

The store holds sizes, names and times, not the text of a message or a tool result. Each row keeps the byte offset of its line in the transcript, so the text can be read from there.

Times are milliseconds since 1970 in UTC.

## What a parse reports

After the row counts, a parse lists anything it could not account for: lines it could not read, record types it does not recognise, tool results with no tool call, and requests that appear in more than one transcript file.
