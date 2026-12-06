# Client library and CLI

The joint client uses `https://faucet.eqty.me/api/v3`. A single proof earns ETH and EQTY atomically; it never runs a second solver for the companion reward.

```sh
eqty-faucet mine --address 0xYOUR_ADDRESS
eqty-faucet mine --address 0xYOUR_ADDRESS --until 10 EQTY
eqty-faucet mine --address 0xYOUR_ADDRESS --until 0.01 ETH
eqty-faucet mine --address 0xYOUR_ADDRESS --duration 5m
eqty-faucet mine --address 0xYOUR_ADDRESS --continuous
eqty-faucet status
eqty-faucet payout --wait 30s
```

Base Sepolia and one CPU thread are defaults. Without explicit bounds, the client uses the larger of the proof counts needed to reach each minimum payout. At the approved policy, 40 proofs earn 0.01 ETH and 10 EQTY. `--until AMOUNT ASSET` counts newly earned credit this run, excluding existing balances; the target rounds up to whole proofs. `--duration` alone is time-bounded; combined with `--until`, whichever bound is reached first stops the run. `--continuous` conflicts with both. Ctrl-C stops local workers and keeps uncertain requests for recovery.

The default joint state lives under the OS user's normal faucet directory, in `joint/eth` and `joint/eqty`. A custom `--state-dir` contains those two children. Both use the same joint session credential with isolated payout intents. Old state is retained: explicit `--asset eqty` or `--asset eth` selects legacy status/payout behavior and directories. Legacy endpoints reject new single-asset work after joint migration. Do not copy or delete old state to bypass pauses.

`status` reads both assets. `payout` independently handles eligible balances, skips sub-minimum balances, and resumes saved payout intents. Each amount is capped at its asset's maximum; `--wait` shares one deadline across pending transfers. Only `confirmed` establishes receipt. Automatic payouts can remain pending while bounded mining continues. A target measures credit earned, not coins already received.

Rust callers use `JointClient::open`, `prepare`, and `mine(JointOptions, CancellationToken, callback)`. `JointOptions::default()` sets the same safe defaults as the CLI. `Goal` selects either asset for a new-credit target. `MiningSummary.companion` contains EQTY earnings and balance. The underlying `FaucetClient` remains available for legacy state and payout recovery.

The JSON stream's primary asset is ETH. `companion` announces EQTY. `asset_event` contains `asset` plus nested `data`; it carries companion credit/payout events and either asset's manual payout. `stopped.summary.companion` reports EQTY, separate from the primary ETH fields. Amounts remain exact integer strings in each asset's units.

## Output selection

A normal terminal shows readable ETH and test-EQTY balances, a live activity indicator, the requested amount and CPU/time limits, and payout progress. Monetary amounts use the service's decimals, and only a confirmed transfer is labelled received. Earlier session credit is shown as available credit, not as fresh earnings toward the current target.

Agent execution and redirected stdout select newline-delimited JSON automatically. Agent detection follows the letsrunit cucumber runner: nonempty `CODEX_CI`, `CLAUDECODE`, `GEMINI_CLI` or `CURSOR_AGENT` signals; desktop Codex's `CODEX_THREAD_ID` is also recognized. Empty, whitespace-only, `0` and `false` values are disabled (case-insensitive). These are formatting hints; requests use the same authentication and limits.

Use `--json` to force machine output, or `--human` to force readable output even inside an agent or pipeline. They are mutually exclusive. Redirected human output is plain text, with no animation or ANSI color. `NO_COLOR` disables colors and `TERM=dumb` disables terminal effects. Agents should keep `--json` explicit for a stable tool contract.

## JSON and exit codes

`--json` writes one JSON object per line to stdout. Human output also uses stdout; human errors use stderr. Session credentials never appear in events. Monetary values and nonces are canonical decimal strings containing integer base units, never floating-point values.

| Event | Fields |
| --- | --- |
| `configured` | `asset`, `recipient`, `threads`; asset includes chain, contract, decimals and reward/payout policy |
| `companion` | `asset`, the EQTY policy |
| `asset_event` | `asset`, `data`, a nested credit or payout event |
| `credited` | `credited`, `duplicate`, `balance`; a recovered duplicate describes the original credited amount, do not add it again to the current balance |
| `payout` | `payout`, `explorer_links`; payout includes durable ID, state, hashes and confirmation count |
| `stopped` | `summary` with `reason` (`duration`, `target`, `interrupted`), `earned_this_run`, `balance`, optional EQTY `companion` |
| `status` | `status` with asset, recipient, balance and pending payouts |
| `error` | `exit_code`, `message`; no remote message or request URL is echoed |

| Exit | Meaning |
| --- | --- |
| 0 | Command completed or clean bounded/interrupted stop; inspect payout state for confirmation |
| 2 | Invalid input, incompatible saved session or missing session |
| 3 | Policy/capacity/treasury pause or insufficient payout credit |
| 4 | Recoverable network/overload failure after bounded retries |
| 5 | Protocol, state, storage, solver or definitive payout failure |

Clap syntax errors and `--help` are handled before application execution and use standard command-line text, even with `--json`.

## Resume and credentials

The platform's user-local application data directory is the default; `--state-dir` overrides it. Keep separate directories per endpoint, recipient and asset. A lock prevents concurrent processes from consuming the same session. Writes replace state atomically. Unix files require mode 0600 and private directories; Windows encrypts the state using current-user DPAPI. Back up the state privately if its credit matters. Deleting state loses access to its bearer credential; possession of the recipient address cannot restore it.

Endpoints require HTTPS except literal loopback IP addresses for local tests. Credentials cannot be embedded in an endpoint. Authenticated redirects are never followed, and existing sessions cannot be redirected to a different endpoint. Unknown fields, oversized responses, inconsistent balances and altered challenge bindings fail closed. Transient operations back off for at most three retries, respecting bounded retry hints. Exact proofs and payout idempotency keys survive interruption, avoiding new payment intents for uncertain outcomes.

## Rust library

Use `JointClient::open`, `prepare`, then `mine` with `JointOptions`, a `CancellationToken` and an event callback. `status`, `payout` and bounded `track_payout` share the same state, validation and recovery logic. See [`bounded.rs`](../crates/client/examples/bounded.rs) for a complete foreground example. The lower-level `Api` is available when implementing a separate transport consumer, but then the caller owns persistence and reconciliation.

```sh
cargo run --locked -p eqty-faucet-client --example bounded -- http://127.0.0.1:PORT/api/v3 ./library-session 0x0505050505050505050505050505050505050505
```

Tested failure paths include lost proof/payout responses, interrupted proof recovery, resumed targets, pending payout reconciliation/confirmation, stale proofs, overload, wrong-recipient challenges, insecure endpoints, authenticated redirects, private state and locking. The release CI runs the library and real CLI integration tests on Linux/macOS x64 and ARM64, plus Windows x64 MSVC. Real test-EQTY receipts were verified independently through the published library and the package-manager-installed CLI. Local fixture transactions remain simulated; public availability and currently verified package versions are recorded in the [release guide](releases.md).
