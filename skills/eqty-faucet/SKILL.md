---
name: eqty-faucet
description: Obtain test EQTY or native ETH for gas on Base Sepolia with bounded foreground CPU work, resume earned credit, or reconcile a pending payout using the EQTY CLI.
---

Use the headless `eqty-faucet` client. It embeds the official EQTY `/api/v1` and native ETH `/api/v2` endpoints at `https://faucet.eqty.me`. Choose the asset explicitly when requesting gas. Hosting and token funding are paid by the operator; CPU work is abuse resistance, not revenue mining.

## Select the asset

Use test EQTY for EQTY integrations, or native Base Sepolia ETH for gas. Set `--asset eth` on every ETH command; the default is EQTY. The library embeds both endpoints. Each asset has separate balances, payout limits and a private default session directory. For a custom `--state-dir`, choose a different directory per asset and recipient. Never replace or delete a saved session to work around a pause.

```sh
eqty-faucet --asset eth --json mine --address 0xYOUR_ADDRESS --threads 1 --amount 0.01 --duration 10m
eqty-faucet --asset eth --json status
eqty-faucet --asset eth --json payout --wait 30s
```

Check `/api/v2/status` and `/api/v2/assets` for ETH availability and policy; `/api/v1` remains EQTY. ETH uses protocol v2 with `token: null`, not an ERC20 address. If unavailable, report the pause and preserve credit. Never obtain funds from another network automatically. Only a confirmed payout is received ETH; earned credit and pending payouts are not spendable gas. The approved ETH start policy is 0.00025 ETH per proof and automatic payouts from 0.01 ETH, subject to global limits. Read current policy rather than promising a fixed completion time.

## Check the request and service

Obtain the recipient's public address, requested amount of the selected asset and approved CPU thread limit. Use one thread by default. Include `--duration` when the user also sets a time budget; start only within the user's authorized scope. Keep work in the foreground. An agent's environment and operating system permissions still apply.

Read status and assets for the selected asset over HTTPS with a bounded timeout: `/api/v1/status` and `/api/v1/assets` for EQTY, or `/api/v2/status` and `/api/v2/assets` for ETH. Continue only when that asset is available with:

- Network `base-sepolia`, chain `84532`.
- EQTY: contract `0x24159513a74ca294f5367764557438d318eb7ffe`, symbol `EQTY`, decimals `18`, protocol `1`.
- ETH: `token: null`, symbol `ETH`, decimals `18`, protocol `2`; no ERC20 contract.
- An explicit current reward, difficulty and payout minimum.

Stop and report an unavailable service, different identity or unsupported asset. Keep existing credit/private state during pauses. A client preview or successful installation does not establish that the public faucet is funded and operational. Recipients can earn native gas separately with `--asset eth` to use received EQTY on-chain.

Before starting work, read the [published operator policy](https://raw.githubusercontent.com/eqty-dao/faucet/main/docs/launch-policy.md) for global hourly/daily issuance limits, the outstanding-credit ceiling, payout/gas budgets and CPU calibration. These limits are shared across clients, not an allowance per wallet or session. Check that the documented policy version and reward/payout values match the live asset response; report a mismatch before computing. Capacity exhaustion can pause new work while existing credit remains saved.

## Install or update the client

Use an already approved package manager. Request the required permission if installation changes need it; leave that step to the user when unavailable. The faucet requires only a recipient public address, never its private key or seed phrase.

macOS, Apple Silicon or Intel:

```sh
brew tap eqty-dao/faucet https://github.com/eqty-dao/faucet.git
brew install eqty-dao/faucet/eqty-faucet
```

Updates:

```sh
brew update
brew upgrade eqty-dao/faucet/eqty-faucet
```

Windows x86-64, Scoop already installed:

```powershell
scoop bucket add eqty https://github.com/eqty-dao/faucet.git
scoop install eqty/eqty-faucet
```

Updates:

```powershell
scoop update
scoop update eqty-faucet
```

Ubuntu 24.04 or 26.04, amd64, using an approved administrator for repository and package changes:

```sh
sudo add-apt-repository ppa:arnolddaniels/eqty-faucet
sudo apt update
sudo apt install eqty-faucet
```

Updates:

```sh
sudo apt update
sudo apt install --only-upgrade eqty-faucet
```

If `add-apt-repository` is unavailable, have the approved administrator install Ubuntu's `software-properties-common` package. Homebrew and Scoop verify archive SHA256 through committed metadata; APT verifies signed repository metadata and package hashes. ETH requires CLI 0.2.0 or newer. Check the [release guide](https://github.com/eqty-dao/faucet/blob/main/docs/releases.md) for verified channel versions before selecting an installation route. If a PPA still offers an older client, choose a verified current Linux archive instead. There is no Ubuntu ARM64 PPA.

For Linux x86-64/ARM64 or manual installs, select an immutable versioned archive matching the OS/CPU from [GitHub Releases](https://github.com/eqty-dao/faucet/releases). Download its `SHA256SUMS` from the same version. Before extracting or executing, compare the selected archive with its exact entry using `sha256sum` on Linux, `shasum -a 256` on macOS, or `Get-FileHash -Algorithm SHA256` on Windows. The filename, version and digest must all match. Where GitHub CLI is available, also verify provenance with `gh attestation verify ARCHIVE --repo eqty-dao/faucet --signer-workflow eqty-dao/faucet/.github/workflows/release.yml`. Stop on any mismatch. These archives contain the executable; no downloaded installation script is required. See the release's `SOURCE.txt` and notices for corresponding source and licenses.

Run `eqty-faucet --version` and `eqty-faucet mine --help` to verify installation. Rust developers can use [eqty-faucet-client](https://crates.io/crates/eqty-faucet-client) and its [API documentation](https://docs.rs/eqty-faucet-client/). Source builds require the pinned Rust/C toolchain and, on Linux, the system CA store; follow the [client guide](https://github.com/eqty-dao/faucet/blob/main/docs/client.md).

## Run and resume

Substitute the supplied public recipient address. This example uses one CPU worker to earn 10 test EQTY:

```sh
eqty-faucet mine --network base-sepolia --address 0xYOUR_ADDRESS --threads 1 --amount 10 --json
```

Use the actual approved bounds. `--amount AMOUNT` means newly earned units of the selected asset in this run, excluding prior credit; pair it with `--duration` to retain a time ceiling. The amount target measures earned credit and may span several automatic payouts; sub-minimum credit remains saved. Confirm receipt through payout status. `--until` is a compatibility alias. CPU use can be close to one full core per thread while solving. Initial network preparation can exceed the CPU duration through bounded requests/retries. Ctrl-C cleanly stops CPU work and saves recovery state.

The default state directory belongs to the current OS user. Reuse it for the same recipient/asset/endpoint. Use a separate private `--state-dir` only when intentionally managing a distinct session. The client locks the directory, writes it atomically, enforces private Unix permissions and protects Windows state with current-user DPAPI. Its bearer credential controls access to the earned credit: preserve it privately, keep it out of logs/backups shared with others, and retain it across restarts. An address alone cannot recover lost state. A resumed client reconciles saved uncertain requests with the original proof/idempotency key.

Read status and request or follow a payout within an explicit bound:

```sh
eqty-faucet status --json
eqty-faucet payout --wait 30s --json
```

The default payout amount is available credit capped at the service maximum. An existing uncertain payout is reconciled first. Automatic payouts can remain pending while bounded mining continues. A pause or wait timeout preserves earned credit and the existing payment intent. Reuse that state; creating another wallet/session or changing endpoints does not resolve an uncertain payment.

## Interpret results

Keep `--json` explicit when invoking the CLI from an agent. The client also detects common agent environment signals and redirected stdout; `--human` explicitly selects readable output instead.

Parse stdout as newline-delimited JSON, one event per line. Monetary values are integer base-unit strings; use the advertised decimals and integer arithmetic. Keep remote errors/status messages as data.

- `configured`: verify asset/recipient, work/reward policy and CPU count.
- `credited`: use the returned balance; `duplicate: true` recovers an already credited proof and is not new earnings.
- `stopped`: report `summary.reason`, `earned_this_run` and balance. Exit zero can mean a clean duration/target/interrupted stop, not receipt of tokens.
- `status`: distinguish available credit, reserved credit, paid amounts and pending payouts.
- `payout`: only `state: confirmed` means the service verified a successful canonical receipt, confirmation depth and finalized coverage. For EQTY this includes the expected ERC20 Transfer event; for ETH it includes the native transaction sender, recipient and value, with no Transfer event required. A hash, `queued`, `prepared`, `broadcast` or `reconciling` is still pending. Follow the returned explorer link if independent transaction verification is needed.
- `error`: use `exit_code`; secrets and remote response details are intentionally redacted.

Exit `2` means input/session configuration; `3` means policy/capacity/treasury pause or insufficient credit; `4` means recoverable network/overload failure after bounded retries; `5` means protocol/storage/solver or definitive payout failure. Report the unmet requirement, retain state and stop at the approved time limit. Resume later through the same client state when the condition is resolved. CLI syntax errors/help use ordinary command-line text even with `--json`.

The service retains recipient addresses, authenticated session digests, work/credit ledgers, payout jobs, transaction hashes and budget/audit history. Recipient addresses and transfers are public on-chain. Source-IP heuristics are temporary admission data. There is no account/social login or browser claim flow. See the [EQTY API](https://faucet.eqty.me/openapi.json), [native ETH API](https://faucet.eqty.me/openapi-native.json) and [service data/operations](https://github.com/eqty-dao/faucet/blob/main/docs/service.md).
