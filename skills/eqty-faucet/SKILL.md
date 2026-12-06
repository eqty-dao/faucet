---
name: eqty-faucet
description: Obtain Base Sepolia ETH and test EQTY together through bounded CPU work, resume saved credit, or reconcile faucet payouts with the headless CLI.
---

Use the native `eqty-faucet` CLI with its built-in `https://faucet.eqty.me/api/v3` endpoint. Every verified proof earns both ETH and EQTY. CPU work controls abuse; it does not fund the faucet.

## Check and run

Obtain the recipient's public wallet address and authorization to spend CPU time. The faucet needs no recipient key or seed phrase. One thread and Base Sepolia are the defaults. Start a bounded foreground run:

```sh
eqty-faucet --json mine --address 0xYOUR_ADDRESS
```

Without explicit bounds, the run stops once its new credit meets both minimum payout thresholds. At the approved start policy this means 0.01 ETH plus 10 test EQTY. Credit from earlier runs does not count toward the goal. Automatic payouts use the available balance, including earlier credit. Only confirmed payouts are received tokens.

Use `--until AMOUNT ASSET` for a different new-credit goal, such as `--until 0.02 ETH` or `--until 20 EQTY`. Either choice still earns both rewards. `--duration 5m` sets a time bound; with `--until`, the first bound reached stops work. `--continuous` alone removes preset stop conditions and requires explicit authorization for ongoing CPU use. It conflicts with time and amount bounds. Choose more than one `--threads` only with authorization. Ctrl-C stops workers and preserves recovery state.

Before mining, read `/api/v3/status` and `/api/v3/assets` with bounded HTTPS requests. Both assets must be available, with network `base-sepolia`, chain `84532`, the same difficulty and explicit current rewards and payout minima. ETH has `token: null`, symbol `ETH`, decimals `18`. EQTY has contract `0x24159513a74ca294f5367764557438d318eb7ffe`, symbol `EQTY`, decimals `18`. An unavailable service or different identity ends this attempt; preserve saved credit.

Read the [operator policy](https://raw.githubusercontent.com/eqty-dao/faucet/main/docs/launch-policy.md) for shared issuance, liability, payout and gas budgets. They are global limits, not per-wallet allowances. Report a documented/live policy mismatch before computing. Initial network preparation and bounded retries can extend elapsed time beyond the CPU duration.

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

If `add-apt-repository` is unavailable, have the approved administrator install Ubuntu's `software-properties-common` package. Homebrew and Scoop verify archive SHA256 through committed metadata; APT verifies signed repository metadata and package hashes. Joint mining requires a release that supports `/api/v3`; check `mine --help` for `--until AMOUNT ASSET` and `--continuous`. Check the [release guide](https://github.com/eqty-dao/faucet/blob/main/docs/releases.md) for verified channel versions before selecting an installation route. If a PPA still offers an older client, choose a verified current Linux archive instead. There is no Ubuntu ARM64 PPA.

For Linux x86-64/ARM64 or manual installs, select an immutable versioned archive matching the OS/CPU from [GitHub Releases](https://github.com/eqty-dao/faucet/releases). Download its `SHA256SUMS` from the same version. Before extracting or executing, compare the selected archive with its exact entry using `sha256sum` on Linux, `shasum -a 256` on macOS, or `Get-FileHash -Algorithm SHA256` on Windows. The filename, version and digest must all match. Where GitHub CLI is available, also verify provenance with `gh attestation verify ARCHIVE --repo eqty-dao/faucet --signer-workflow eqty-dao/faucet/.github/workflows/release.yml`. Stop on any mismatch. These archives contain the executable; no downloaded installation script is required. See the release's `SOURCE.txt` and notices for corresponding source and licenses.

Run `eqty-faucet --version` and `eqty-faucet mine --help` to verify installation. Rust developers can use [eqty-faucet-client](https://crates.io/crates/eqty-faucet-client) and its [API documentation](https://docs.rs/eqty-faucet-client/). Source builds require the pinned Rust/C toolchain and, on Linux, the system CA store; follow the [client guide](https://github.com/eqty-dao/faucet/blob/main/docs/client.md).

## Resume and follow payouts

Reuse the private state directory for the same recipient and endpoint. The joint session stores two asset states below it. Keep bearer credentials private and retain them across pauses and restarts. An address alone cannot recover lost state. A resumed client reconciles uncertain requests using the original proof or payout idempotency key.

```sh
eqty-faucet --json status
eqty-faucet --json payout --wait 30s
```

`status` reports both balances and pending payouts. `payout` handles each eligible balance independently, capped at its maximum; sub-minimum credit remains saved. `--wait` bounds tracking of both assets together. A pause or timeout keeps payment intents and credit recoverable. For old single-asset sessions, use `--asset eqty` or `--asset eth` with `status` or `payout`; retain their existing private state. Legacy mining is disabled in the joint deployment.

## Interpret results

Use explicit `--json` for agents. Stdout is newline-delimited JSON; amounts are integer base-unit strings. The CLI also detects common agent signals and redirected output. `--human` selects readable output.

- `configured` describes the ETH asset, recipient and CPU count; `companion` describes the EQTY reward policy.
- `credited` reports ETH credit. `asset_event` wraps EQTY credit or payout data in `data` with its `asset`. Manual payouts for either asset also use `asset_event`. A duplicate recovers existing credit, not new earnings.
- `stopped` includes ETH `earned_this_run` and balance plus the EQTY `companion` summary. A target, duration or interrupted stop is not proof of receipt.
- `status` distinguishes available credit, reserved credit, paid amounts and pending payouts for the named asset.
- `payout` with `state: confirmed` means the service verified the canonical receipt, confirmation depth and finalized coverage. EQTY requires the expected ERC20 Transfer; ETH requires matching native sender, recipient and value. Other states and transaction hashes remain pending.
- `error` supplies a redacted error and `exit_code`. Exit `2` means input/session configuration; `3` policy/capacity/treasury pause or insufficient credit; `4` bounded network/overload failure; `5` protocol/storage/solver or definitive payout failure. Retain private state and report the unmet requirement.

Addresses and transfers are public on-chain. The service retains authenticated session digests, work/credit ledgers, payout jobs, transaction hashes and budget/audit history. Source-IP heuristics are temporary admission data. Read the [joint API](https://faucet.eqty.me/openapi-joint.json) and [service guide](https://github.com/eqty-dao/faucet/blob/main/docs/service.md) for protocol and retention details.
