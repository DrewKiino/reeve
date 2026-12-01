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

The first page lists every session with its requests, tokens and cost at API prices. A session's page shows which agent spent what, how large the main thread's context was at each request, tokens per day, where the time went, and every tool it called. The button in the header reads whatever the transcripts have gained since the page loaded.

## What the store holds

The transcripts stay the source of truth and reeve never changes them. The store is a copy that can be deleted and rebuilt at any time.

| Table | One row for each |
|---|---|
| `session` | session, with its title and the harness's own cost and duration totals |
| `agent` | main thread or subagent, with the tool call that started a subagent |
| `request_attempt` | request sent to the model |
| `request` | request the model answered, with its four token counts |
| `tool_call` | tool call, with when it was called and when its result came back |
| `prompt` | message sent to an agent that is not a tool result |
| `compaction` | compaction, with the tokens before and after |
| `transcript_file` | transcript file, with how far it has been read |
| `record_type_count` | record type in a file, with how reeve handled it |

The store holds sizes, names and times, not the text of a message or a tool result. Each row keeps the byte offset of its line in the transcript, so the text can be read from there.

Times are milliseconds since 1970 in UTC.

## What a parse reports

After the row counts, a parse lists anything it could not account for: lines it could not read, record types it does not recognise, tool results with no tool call, and requests that appear in more than one transcript file.
