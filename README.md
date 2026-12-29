![reeve](assets/hero.jpg)

Reeve shows where your Claude Code agents spend their time and tokens. It keeps every line of your session transcripts in its own SQLite file, where you can query them with SQL, and serves the accounts as a local website.

A reeve was the manor official who kept the accounts and answered for them at the yearly audit.

## Install

```
git clone https://github.com/DrewKiino/reeve
cd reeve
make build
```

The program is `target/release/reeve`, or `reeve.exe` on Windows, where `cargo build --release` does the same as `make build`. It needs Rust, which picks up the version in `rust-toolchain.toml` by itself.

## Use

```
reeve serve
```

Reeve reads every transcript in the Claude folders it watches, `~/.claude` to begin with, then shows the accounts at `http://127.0.0.1:7333`. Only this machine can open it. Each later run reads only what the transcripts have gained.

`reeve parse` reads without serving. `--rebuild` makes every table again from the lines the store keeps, and `--store FILE` keeps the store somewhere else, which is `~/.reeve/reeve.sqlite` otherwise.

`reeve export tokens-per-agent` saves the overview's tokens per agent chart as a PNG, `tokens-per-agent.png` in this folder unless `--out FILE` names another.

### Keep reading in the background

```
reeve farm start
reeve farm stop
reeve status
```

`farm start` reads new lines within seconds of their being written, and starts again after a restart. The system tells it which files changed, and it looks through every folder once in five minutes. `farm stop` turns that off until the next `farm start`. `status` shows whether the farm is on, the folders it watches, and how much of each is not read yet.

```
reeve farm add ~/.claude-2 --name second
reeve farm remove second
```

`farm add` watches another Claude folder. A session that is in two folders is kept once, and `agent_run.folders` names both.

### Ask questions

```
reeve query "SELECT author, text FROM message ORDER BY at_ms DESC LIMIT 20"
```

`--json` answers as JSON. A question cannot change the store. [What the store holds](docs/how-reeve-counts.md#what-the-store-holds) lists the tables.

`reeve check` rebuilds every transcript from the store and compares it with the file.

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

## More

- [How reeve counts](docs/how-reeve-counts.md): the counting in full, and what the store holds.
- [The tests](docs/tests.md): every test reeve has measured, with each run's numbers.
- [squire](https://github.com/DrewKiino/squire): launches Claude Code agents lean, built on what reeve measured.

MIT licensed.
