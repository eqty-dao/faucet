# Headless client

The Rust library and CLI implement the same flow. Check [GitHub Releases](https://github.com/eqty-dao/faucet/releases) for published client versions, the [release guide](releases.md) for package-channel publication gates, and the public `/api/v1/status` and `/api/v1/assets` before starting work. Public deployment acceptance is tracked separately in the [deployment guide](deployment.md). The local test fixture exercises real HashWX work and HTTP, but its balances and transaction hashes are simulated, in memory, and have no on-chain value.

## Local development

Install Rust 1.97.1 and a C11 compiler. HTTPS uses the system trust store; Linux source/archive users also need the distribution's `ca-certificates` package. The Ubuntu package declares this runtime dependency. Build the client from this repository:

```sh
cargo build --release --locked -p eqty-faucet
cargo run --locked -p eqty-faucet-client --features test-support --example test_service
```

Keep the fixture running. Copy its printed loopback endpoint into another terminal. Use a new state directory under a directory you own. The client creates it with mode 0700 on Unix; an existing shared directory is rejected. Replace the address with your own test recipient if desired. The fixture does not send tokens.

```sh
target/release/eqty-faucet --endpoint http://127.0.0.1:PORT/api/v1 --state-dir ./local-session --json mine --address 0x0505050505050505050505050505050505050505 --threads 1 --amount 0.000005 --duration 30s
target/release/eqty-faucet --endpoint http://127.0.0.1:PORT/api/v1 --state-dir ./local-session --json status
```

The fixture uses six decimals, one base unit per proof, and automatic payouts at three base units. These are deliberately easy test values, not production economics. Stop it with Ctrl-C. Restarting the fixture resets its server state; start a new client state directory for that new fixture instance. The fixture is compiled only with the explicit `test-support` feature, not into a normal client build.

## Commands and limits

Normal use embeds `https://faucet.eqty.me/api/v1`:

```sh
eqty-faucet mine --network base-sepolia --address 0xYOUR_ADDRESS --threads 1 --amount 10
eqty-faucet status
eqty-faucet payout --wait 30s
```

These production commands require the service to be deployed. `--amount` accepts a decimal test-EQTY amount and counts newly earned credit in this invocation, excluding prior credit recovered on startup. Amounts use integer arithmetic, with precision from the advertised asset. Supply `--duration` with `--amount` to enforce both bounds. Specify `--amount` to choose how much to earn; there is no implicit time limit. A duration-only run remains supported. `--until` remains a compatibility alias for `--amount`. One CPU thread is the default; 1 through 256 threads and durations up to 24 hours are accepted. No daemon or automatic background startup exists.

A token target may span several automatic payouts and may exceed the single-payout maximum. Mining credits work in whole proofs, so an arbitrary target can be exceeded by less than one proof reward. The target measures earned credit, not confirmed receipt: credit below the payout minimum remains saved and pending transfers must still be followed to confirmation.

Mining stops on the first duration/target/Ctrl-C condition. Pending HTTP outcomes are persisted before transmission and recovered next time. A slow network request can outlast the mining deadline only during initial session preparation, where requests have a 15-second timeout and transient reads have at most three retries. CPU workers stop when the mining invocation returns. Run `payout --wait 30s` to follow a payout for an additional explicit bound; without `--wait`, payout returns its current state immediately. A wait timeout leaves it pending and resumes the same intent next time. Automatic payouts are reconciled while mining continues within its original limits.

`status` reads current balances and pending payouts. `payout --amount AMOUNT` selects an amount; the default is available credit capped at the service maximum. When a payout already has an uncertain/pending outcome, `payout` reconciles that existing intent first, including its original amount. Starting another request requires resolving that intent. Failed payouts are reported as failures. Only a `confirmed` payout is reported as received; broadcast hashes and explorer links alone are not confirmation.

V1 supports test EQTY ERC-20 on Base Sepolia, chain 84532. It does not supply native ETH or recipient gas. No recipient key, seed phrase, prior balance, browser, captcha or social account is needed.

## Output selection

A normal terminal shows readable test-EQTY balances, a live activity indicator, the requested amount and CPU/time limits, and payout progress. Monetary amounts use the service's decimals, and only a confirmed transfer is labelled received. Earlier session credit is shown as available credit, not as fresh earnings toward the current target.

Agent execution and redirected stdout select newline-delimited JSON automatically. Agent detection follows the letsrunit cucumber runner: nonempty `CODEX_CI`, `CLAUDECODE`, `GEMINI_CLI` or `CURSOR_AGENT` signals; desktop Codex's `CODEX_THREAD_ID` is also recognized. Empty, whitespace-only, `0` and `false` values are disabled (case-insensitive). These are formatting hints; requests use the same authentication and limits.

Use `--json` to force machine output, or `--human` to force readable output even inside an agent or pipeline. They are mutually exclusive. Redirected human output is plain text, with no animation or ANSI color. `NO_COLOR` disables colors and `TERM=dumb` disables terminal effects. Agents should keep `--json` explicit for a stable tool contract.

## JSON and exit codes

`--json` writes one JSON object per line to stdout. Human output also uses stdout; human errors use stderr. Session credentials never appear in events. Monetary values and nonces are canonical decimal strings containing integer base units, never floating-point values.

| Event | Fields |
| --- | --- |
| `configured` | `asset`, `recipient`, `threads`; asset includes chain, contract, decimals and reward/payout policy |
| `credited` | `credited`, `duplicate`, `balance`; a recovered duplicate describes the original credited amount, do not add it again to the current balance |
| `payout` | `payout`, `explorer_links`; payout includes durable ID, state, hashes and confirmation count |
| `stopped` | `summary` with `reason` (`duration`, `target`, `interrupted`), `earned_this_run`, `balance` |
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

Use `FaucetClient::open`, `prepare`, then `mine` with `MiningOptions`, a `CancellationToken` and an event callback. `status`, `payout` and bounded `track_payout` share the same state, validation and recovery logic. See [`bounded.rs`](../crates/client/examples/bounded.rs) for a complete foreground example. The lower-level `Api` is available when implementing a separate transport consumer, but then the caller owns persistence and reconciliation.

```sh
cargo run --locked -p eqty-faucet-client --example bounded -- http://127.0.0.1:PORT/api/v1 ./library-session 0x0505050505050505050505050505050505050505
```

Tested failure paths include lost proof/payout responses, interrupted proof recovery, resumed targets, pending payout reconciliation/confirmation, stale proofs, overload, wrong-recipient challenges, insecure endpoints, authenticated redirects, private state and locking. The release CI runs the library and real CLI integration tests on Linux/macOS x64 and ARM64, plus Windows x64 MSVC. Real test-EQTY receipts were verified independently through the published library and the package-manager-installed CLI. Local fixture transactions remain simulated; public availability and currently verified package versions are recorded in the [release guide](releases.md).

## Native Base Sepolia ETH

Select ETH explicitly on each command: `eqty-faucet --asset eth mine --address 0xYOUR_ADDRESS --amount 0.01`, then `eqty-faucet --asset eth status` or `eqty-faucet --asset eth payout --wait 30s`. The Rust library embeds the native `/api/v2` endpoint through `FaucetAsset::Eth.endpoint()`; call `prepare_asset(FaucetAsset::Eth, "base-sepolia", recipient)`. Existing `prepare` calls select EQTY. Native CLI state defaults to an `eth` subdirectory; custom state directories remain endpoint, asset and recipient bound.

Amounts and output use the selected asset's symbol and decimals. A 0.01-ETH target means new credit, not an already confirmed receipt. Existing v1 EQTY sessions and canonical proof bytes remain compatible. Native protocol v2 represents the currency with `token: null`; clients must not invent an ERC20 contract address. Never use ETH earned credit as spendable gas until its payout is confirmed.
