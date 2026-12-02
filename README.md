![reeve](assets/hero.jpg)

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

The accounts are in tokens, split by input, cache write and cache read. The transcripts carry no prices, so a session's page prices each agent's requests from a table of list prices in `list_prices.rs`. A model is in that table only when its prices reproduce the harness's own cost figures: Opus 5.5 to the cent on every run of the board tests, and Sonnet 5.5 on 508 of 518 sessions that used no other model. An agent that used any other model shows no cost.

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

`board tools` is an MCP server on standard input and output. It gives an agent five tools. `about` answers first: where a function, type or file is, what is known about it, and where it is used. `findings` gives the full claims behind what `about` named. `search`, `outline` and `read` give hits and lines, and lead with what is known about them. Findings that cite the same lines are merged into one known place, ranked by how many agents reached it and whether its text still stands. Without `--board` nothing is known and there is no `findings` tool. `--describe` prints what was opened and stops.

Two tests on 2026-12-01 replayed one read-only agent, whose job is to check a draft plan against the code. Neither showed a saving. With the stock tools three runs used 6.3M, 7.3M and 17.1M tokens. With these tools three runs used 8.3M, 12.0M and 14.7M. The agent opened with `about` four times, then searched and read about a hundred times as before, and never called `findings`.

A third test replayed an agent whose job is to work out how the code behaves. With the stock tools three runs used 5.4M, 4.2M and 4.7M tokens. With these tools three runs used 3.6M, 2.6M and 4.4M. Both read the same amount of code, about 140K tokens. These tools made fewer requests, 35 on average against 47, because `read` takes several ranges in one call. `about` was called two or three times a run and `findings` once in all three, so the difference is not from what the board knows.

A fourth test kept the stock tools and changed only that agent's prompt. With the board's 59 warmest facts about the files the prompt names pasted in, three runs used 5.1M, 5.9M and 4.4M tokens, no lower than stock. With the full correct answer pasted in, three runs used 2.8M, 3.2M and 2.9M, which is 38% lower on average. Handed the answer, the agent still read about 100K tokens of code to check it, against about 140K without.

A fifth test combined the full answer in the prompt with these tools. Three runs used 1.9M, 2.0M and 1.2M tokens, 65% lower than the stock tools on average, in 23 requests against 47. The same agent had used 10.6M when it first ran inside a session that carried about 70K tokens of system prompt and tool definitions on every request; every run in these tests was started from the command line with none of that.

A sixth test kept the stock tools and no answer, and changed only how that agent was told to work. Three runs of each, against the stock runs of the third test.

| Told to | Tokens per run | Requests | Code read | Cost at list prices |
|---|---|---|---|---|
| nothing (stock) | 5.4M, 4.2M, 4.7M | 47 | 141K | $2.81 |
| make every independent call in the same turn | 1.9M, 2.0M, 2.6M | 17 | 166K | $2.45 |
| locate with searches only, then send every read in one turn | 1.4M, 1.2M, 1.4M | 17 | 146K | $2.20 |
| read a list of 40 ranges first, taken from a stock run | 0.7M, 1.1M, 0.9M | 8 | 121K | $1.82 |
| answer three of the nine questions, as one of three agents | 3.7M, 4.1M, 5.3M for the three together | 70 | 248K | $3.90 |

One line of instruction cut the requests further than the board tools did. Locating first cut tokens again at the same number of requests, because the code entered the context later. Three small agents saved nothing: together they read more code and made more requests than one agent. Cost fell much less than tokens in every row, because a token sent again is billed at the cache read rate, well below a token read for the first time or written. The prompts are `prompt-batch-line.txt`, `prompt-locate-then-read.txt`, `prompt-reading-list.txt` and `prompt-part-1.txt` to `prompt-part-3.txt` in the run folder. Whether any report is correct was not checked.

A seventh test checked the reports of the sixth, twelve in all, in two ways.

The first counts places. A place is ten lines of a file that a report cites. Of the places two stock reports both cite, the third stock report cites 88% on average, the batching reports 84%, the reading list reports 82% and the locate-first reports 74%.

The second is a grader for each report: an agent that is not told how the report was made, reads the cited code, runs the searches behind every "only", "never" and count, and lists the claims it can quote code against.

| Report from | Claims checked | Wrong | Wrong in each run |
|---|---|---|---|
| stock | 453 | 9 | 2, 4, 3 |
| told to batch | 408 | 9 | 7, 1, 1 |
| told to locate first | 408 | 15 | 1, 4, 10 |
| handed a reading list | 463 | 8 | 1, 4, 3 |

Forty of the 41 wrong verdicts were checked by hand against the code and all forty held. Most are a count that is off or a search said to have one hit that has more. Five of the ten in the third locate-first run are functions the report says it could not locate, each of which is defined in `document.rs` or `paint_tree.rs`. So the claims are right about as often however the agent was told to work, the batching line loses nothing that three runs can show, and locating first gives a thinner report. A grader does not see what a report leaves out, and each report had one grader. The grader's prompt is `grade-head.txt` in the run folder, and the graders cost $15.55 together.

An eighth test ran the batching line on a second agent, "Recon: planner list and checks", which started in the same second as the first on the same code and answers ten other questions. Three runs of each, and a grader on each report as in the seventh test.

| Told to | Tokens per run | Requests | Code read | Cost at list prices | Places cited | Wrong claims |
|---|---|---|---|---|---|---|
| nothing (stock) | 4.0M, 5.3M, 5.1M | 47 | 148K | $2.83 | 84% | 2 of 370 |
| make every independent call in the same turn | 1.9M, 1.6M, 3.0M | 18 | 167K | $2.37 | 80% | 4 of 350 |

The line did on this agent what it did on the first: 54% fewer tokens against 55%, 18 requests against 17, and every run below every stock run. The places cited are again within the range of the stock runs, 71 to 93% against 79 to 89%. All six wrong verdicts held when checked by hand. The prompts are in `planner/` in the run folder.

A ninth test put a substitute in place of the harness's own tool for launching agents. A main session was started with the Agent tool disallowed and one MCP tool, `launch_agent`, that starts a reader from the command line with none of the session's context, adds the batching line and hands back its report. The session was told only to launch Explore agents in parallel for the two briefs of the earlier tests. It called the substitute for both without being told to. Each call blocked for more than three minutes and returned.

| Reader | Inside the original session | Through the substitute, two runs |
|---|---|---|
| style and layout call | 10.6M tokens, 55 requests, starts at 65.8K, $3.84 | 1.3M and 1.6M tokens, 15 requests each, starts at 5.8K, $1.85 and $2.23 |
| planner list and checks | 9.7M tokens, 53 requests, starts at 65.3K, $3.65 | 1.7M and 2.5M tokens, 14 and 20 requests, starts at 5.6K, $2.15 and $2.46 |

The costs are at list prices. A reader started from the command line writes its cache at the one hour price, $8 a million tokens for Opus 5.5, and a subagent inside a session at the five minute price, $5.

The main session made three requests and used 121K and 124K tokens. In the first run the two calls were sent in one turn and ran one after the other, 410 seconds in all: the harness overlaps an MCP tool's calls only when the tool is marked read only. With `readOnlyHint` set they ran together, 243 seconds. The main session here was itself started with none of the usual context, and these reports were not graded. The substitute is `shim/` in the run folder.

A tenth test did for a reviewer what the earlier tests did for a reader. The agent it measures against is `lean-reviewer`, a subagent inside a session with two tools, Bash and Read, and one paragraph of instructions. Two review briefs from recorded sessions were run again word for word, both on quiver: one commit of 13 files, and a range of four commits. Three ways, three runs each: `lean-reviewer` launched inside a full session, the same reviewer started from the command line with none of the session's context, and that with the batching line added.

| Brief | Reviewer | Starts at | Tokens per run | Requests | Cost at list prices | Seconds |
|---|---|---|---|---|---|---|
| one commit | inside a session | 14.4K | 3.3M, 3.0M, 5.3M | 31 | $2.80 | 546 |
| | from the command line | 4.7K | 2.7M, 2.0M, 3.3M | 28 | $2.69 | 456 |
| | with the batching line | 4.7K | 1.3M, 1.3M, 1.3M | 12 | $2.61 | 424 |
| four commits | inside a session | 14.8K | 6.0M, 5.3M, 4.2M | 48 | $2.64 | 426 |
| | from the command line | 5.0K | 2.1M, 4.3M, 3.6M | 41 | $2.33 | 337 |
| | with the batching line | 5.1K | 1.4M, 3.0M, 1.0M | 21 | $1.97 | 294 |

With the line the reviewer used 65% fewer tokens on both briefs, and 7% and 26% fewer dollars. A review writes 27K to 65K tokens of thinking and report, which no way of starting it changes, and a run from the command line pays the one hour price for what it writes to the cache.

A grader read each report against the code and judged every finding real, wrong or unclear, not knowing which reviewer wrote it.

| Brief | Reviewer | Findings judged real | Judged wrong | Places cited | Bugs later fixed, of 9 |
|---|---|---|---|---|---|
| one commit | inside a session | 15, 8, 10 | 0, 0, 0 | 78% | 4, 3, 4 |
| | from the command line | 18, 10, 14 | 0, 0, 0 | 75% | 5, 3, 4 |
| | with the batching line | 10, 13, 14 | 0, 0, 0 | 71% | 6, 6, 5 |
| four commits | inside a session | 11, 7, 7 | 1, 1, 1 | 46% | |
| | from the command line | 11, 9, 11 | 1, 0, 1 | 43% | |
| | with the batching line | 7, 11, 9 | 1, 1, 0 | 57% | |

Places cited is the measure of the seventh test: the share of the ten-line places two of the in-session reports both cite, with the third held out. The in-session runs ranged from 67 to 88% on the first brief and 38 to 50% on the second, where two reports share only six to eight places. The last column counts nine bugs that a later commit fixed after the recorded review of that commit, matched to each report's findings by reading them. Six of the eight wrong verdicts are one mistaken detail that reports of all three kinds made, a duplicate row said to fail where the insert ignores it; that one was checked by hand and held.

Not run: `lean-reviewer` inside a session with the batching line. The briefs, the definitions and the grader prompts are in `reviewer/` in the run folder.

An eleventh test did the same for an agent that writes code. The agent it measures against is `general-purpose`, launched inside a full session. Two coding briefs from one recorded session were run again word for word, both on quiver and both from the same starting commit: one step of a plan in one file, and three steps across four files. Each coder got its own copy of the repo with every later commit taken out. Three ways, three runs each: `general-purpose` inside a session, a coder started from the command line with six tools (Bash, Read, Edit, Write, Grep, Glob), the memory index and the session's tool hooks, and that with the batching line added.

| Brief | Coder | Starts at | Tokens per run | Requests | Cost at list prices | Seconds |
|---|---|---|---|---|---|---|
| one step | inside a session | 103.4K | 6.5M, 8.6M, 5.9M | 37 | $2.95 | 607 |
| | from the command line | 17.7K | 2.9M, 2.8M, 2.5M | 33 | $2.10 | 584 |
| | with the batching line | 17.7K | 2.0M, 1.8M, 1.3M | 18 | $1.96 | 548 |
| three steps | inside a session | 104.0K | 9.8M, 10.6M, 10.8M | 46 | $4.11 | 1,055 |
| | from the command line | 17.7K | 5.4M, 5.9M, 5.7M | 44 | $3.56 | 1,116 |
| | with the batching line | 17.8K | 5.0M, 4.2M, 4.8M | 32 | $3.45 | 1,127 |

With the line the coder used 75% and 55% fewer tokens, and 34% and 16% fewer dollars. Without it, 61% and 45% fewer tokens. A coder started from the command line in the session's folder loads that project's memory index by itself: four first runs that were also handed the index started at 26.4K and are left out of the table.

All 18 results build and lint clean, and none breaks a rule of the brief that a diff or a command can show: no code comments, commits by path, nothing pushed. A grader then read each result against a fixed numbered list of what the brief asks for, 19 requirements for the first brief and 25 for the second, not knowing which coder wrote it.

| Brief | Coder | Requirements judged done | Partly | Wrong | Not done |
|---|---|---|---|---|---|
| one step, of 19 | inside a session | 19, 19, 19 | 0, 0, 0 | 0, 0, 0 | 0, 0, 0 |
| | from the command line | 18, 18, 17 | 1, 1, 2 | 0, 0, 0 | 0, 0, 0 |
| | with the batching line | 19, 19, 19 | 0, 0, 0 | 0, 0, 0 | 0, 0, 0 |
| three steps, of 25 | inside a session | 24, 21, 23 | 1, 2, 2 | 0, 2, 0 | 0, 0, 0 |
| | from the command line | 24, 24, 22 | 1, 1, 3 | 0, 0, 0 | 0, 0, 0 |
| | with the batching line | 24, 23, 24 | 1, 2, 1 | 0, 0, 0 | 0, 0, 0 |

Every verdict short of done was read by hand. One is a real gap, and coders of all three kinds left it: of the two loops that reopen the worker's link, one does not send the event the brief asks for on every return, in two of the three in-session results and one of three of each other kind. The rest is the grader, one per result, judging the same code differently: the three verdicts against the command line coder on the first brief are for code of the same shape another grader passed in the in-session results, one of the two wrong verdicts is for an order of two lines that eight of the nine results share, and one requirement of the list asks for more than the brief does and cost every result of the second brief a verdict. One more is a change a coder made on purpose and reported in its hand-over: it sweeps a job's processes before it reaps the job's first process, not after, so that process's id cannot pass to another job in between.

Not covered: a coder that is sent more messages after its brief, which is where most of the tokens of recorded coders are. The plan the briefs point at had been edited after the recorded runs, so every coder here used fewer requests than the recorded ones. The briefs, the requirement lists, the grader prompt and each run's verdicts are in `coder/test/` in the run folder.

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
