![reeve](assets/hero.jpg)

Reeve shows where your Claude Code agents spend their time and tokens. It reads your session transcripts into its own SQLite file and serves the accounts as a local website.

A reeve was the manor official who kept the accounts and answered for them at the yearly audit.

## Install

```
git clone https://github.com/DrewKiino/reeve
cd reeve
make build
```

The program is `target/release/reeve`. It needs Rust, which picks up the version in `rust-toolchain.toml` by itself.

## Use

```
reeve serve
```

Reeve reads every transcript under `~/.claude/projects`, then shows the accounts at `http://127.0.0.1:7333`. Only this machine can open it. Each later run reads only what the transcripts have gained.

## What it shows

| Page | What you see |
|---|---|
| All sessions | Every session with its project, requests, subagents, tokens and cost at API prices, plus tokens per day |
| Where the tokens went | Every token of a session, charged to what caused it: tool results, tool calls, thinking, replies, your messages, what the harness attached, compaction summaries, and the context each agent starts with |
| By tool | Tokens per tool, Bash split by the program each command ran, and the costliest single tool calls |
| What was read | The files that cost the most to read, how many agents read each file, and how much of every read had been read before, by another agent, before a compaction or still in context |
| Who spent it | Every agent in the session, main thread and subagents, with its requests, tokens, cost, largest context and time working |
| Context size | How large the main thread's context was at each request, and where compactions cut it back |
| Where the time went | Time the model worked, tools ran and the session waited on you, for the main thread and for subagents |
| Tools, by time | Every tool call and how long it took to return |

`reeve parse` reads without serving. `--rebuild` reads everything again, and `--store FILE` keeps the store somewhere else.

## How it counts

Every request sends the whole context again. So a 10K tool result read early costs 10K tokens at every later request, until a compaction removes it. Reeve charges each request's tokens to the pieces in the context at that moment, so every token of a session is counted once, against what caused it.

## What it found

- **Where an agent starts costs the most.** A subagent inside a session starts with about 65K tokens of context and sends them again with every request. Started on its own from the command line, it starts at about 6K.
- **One line of instruction halves the tokens.** Told to "make every independent tool call in the same turn", a reader used 55% fewer tokens, and graders found its answers about as accurate.
- **Shared knowledge saves little.** Handed the full correct answer, an agent still read the code to check it and saved 38%. A shared board of what earlier agents found saved nothing.
- **Dollars fall less than tokens**, because most tokens are cache reads, billed far below fresh input.

[squire](https://github.com/DrewKiino/squire) puts the first two findings to work.

## More

- [How reeve counts](docs/how-reeve-counts.md): the counting in full, and what the store holds.
- [The tests](docs/tests.md): every test behind these findings, with each run's numbers.

MIT licensed.
