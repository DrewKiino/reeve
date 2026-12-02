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

`reeve parse` reads without serving. `--rebuild` reads everything again, and `--store FILE` keeps the store somewhere else.

## What it shows

One real session, as reeve accounts for it: 3.9 hours, a main thread and 9 subagents, 880 requests, 216.2M tokens through the model, $117 at API prices.

| Where the tokens went | Tokens | Share |
|---|---|---|
| Context each agent starts with | 84.9M | 39% |
| Tool results | 70.5M | 33% |
| What the harness attached | 25.0M | 12% |
| Tool calls the model wrote | 16.6M | 8% |
| Thinking | 13.4M | 6% |
| Your messages | 4.0M | 2% |
| Replies | 1.1M | 1% |
| Compaction summaries | 0.7M | 0.3% |
| **All** | **216.2M** | **100%** |

The same session's page also shows:

| | |
|---|---|
| Tokens by tool | Bash 43.0M, Read 16.7M, Edit 6.1M |
| Read before | 43% of the text in tool results had already been read earlier in the session |
| Cache | 97% of the tokens were read again from cache |
| Main thread | 396 of the 880 requests, a largest context of 466K tokens, and 4 compactions |
| Time | 2.5 hours of the model working and 23 minutes of tools running |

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
