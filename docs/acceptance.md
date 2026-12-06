# Pilot acceptance

The pilot is deployed at [faucet.eqty.me](https://faucet.eqty.me). The Rust service, reusable Rust client library, headless CLI, agent skill and public explanation/status page have completed their launch checks. On 2026-12-01 the operator explicitly deferred the remaining Launchpad/PPA work; it remains open in EQFAUCET-7 and is not reported as complete.

## Current patch: 0.1.6

The CLI now selects readable terminal progress for people and unchanged newline-delimited JSON for agents and pipes. Explicit `--human` and `--json` flags override detection. Real PTY checks covered automatic human output, agent JSON in a terminal, dumb terminals and a forced-human pipe. Renderer tests cover exact amounts, payment confirmation, stale balance invalidation, recovery and terminal control escaping. All five native platforms and all three package-manager rehearsals passed the [immutable release workflow](https://github.com/eqty-dao/faucet/actions/runs/46837310576).

The paired service identifies source `f5789ef1bedb287406518f7e692b74d548f44dfe`, matching the attested public release and complete corresponding source. Existing paid-session status was checked in JSON and readable modes without new mining or payouts: 0.75 EQTY available, 10 EQTY paid. Policy version 2 is unchanged; Hub, proxy and PostgreSQL remained running through deployment. See [release identity and channel status](releases.md#current-patch-016). Crates.io 0.1.6 publication awaits explicit operator approval; Launchpad remains deferred.

## Previous patch: 0.1.5

Release 0.1.5 identifies source `cc5da7d612e8877621d9ab76d01efefb73cdb6a7`. Its corresponding-source SHA256 is `d7e695d185d1874e22c985a02e51137e7b393aad9e2e6393d6629d7b4f4f7506`, byte-identical in the public client release and deployed service. The service image is `sha256:b08a67a4895bbb12a8e3ab72fa2c32f58fb30f41ceddced02671e57348e2513b`.

[Exact source CI](https://github.com/eqty-dao/faucet/actions/runs/46771618933), the [native release and all package-manager rehearsals](https://github.com/eqty-dao/faucet/actions/runs/46771701043), and [service image/deployment](https://github.com/eqty-dao/faucet/actions/runs/46771701069) passed. All ten immutable public release assets and the deployed image manifest were checked against hosted-workflow provenance, tag and source identity. The four public Rust crates also identify the same clean source. The Homebrew/Scoop definitions are exact copies of the release-generated metadata.

Policy version 2 raises the maximum single payout to 1,000 test EQTY. Minimum/automatic payouts remain 10; issuance, liability and gas budgets are unchanged. The primary CLI mining input is `--amount`; `--until` remains compatible and `--duration` supplies an optional time ceiling. Targets count fresh earned credit, excluding recovered pending work and previous credit, and do not by themselves establish a confirmed transfer.

A registry-installed CLI 0.1.5 resumed the earlier real paid session. A temporary treasury-availability response safely retained pending work; the explicit bounded resume first recovered its 0.25-EQTY proof, then earned the fresh `--amount 0.25` target. Total new accepted credit across those attempts was 0.5 EQTY, without another payout. Historical confirmed receipts remain intact. Approved policy and backing checks are active; the Hub, Caddy and PostgreSQL were not restarted by the application deployment.

The actual HTTPS page was checked at 320, 390 and 1440 pixels: mobile shows macOS/Windows/Linux logos without terminal/install commands, desktop retains all eight working copy controls, and both layouts have no horizontal overflow or JavaScript errors. Session and payout explanations link to the detailed guides. Launchpad/PPA remains deferred; no 0.1.5 upload or public PPA upgrade is claimed.

## Initial pilot evidence

## Release identity and installation

Service and client release 0.1.4 identify source `bd2fdecfbfa2653b20a0ee012dfac14f48c2db97`. Their complete corresponding-source archive has SHA256 `23b89ee59444cf10b4142905abdbc5b9a8cbef80300e6cf3cb977d3490db84e3`. The deployed service image digest is `sha256:58ec914566a72598f60103efb279b5ca76da2952db883b8ccde6fc59f799abfb`.

- [Exact released core CI](https://github.com/eqty-dao/faucet/actions/runs/46653596302), [client release](https://github.com/eqty-dao/faucet/actions/runs/46654520640) and [service image/deployment](https://github.com/eqty-dao/faucet/actions/runs/46654520600) passed. Published native archives, checksums, licenses and provenance were verified against the released source. All four public Rust crates are available at 0.1.4.
- Actual public [Homebrew/Scoop installation and update](https://github.com/eqty-dao/faucet/actions/runs/46660508068) and [0.1.0-to-0.1.4 upgrades](https://github.com/eqty-dao/faucet/actions/runs/46660620239) passed on macOS ARM64, macOS Intel and Windows x64, including private-state and credit preservation. Both native Linux architectures also have tested release archives.
- Ubuntu 24.04/26.04 amd64 PPA 0.1.3 installation, signed source identity and installed-CLI checks passed. The 0.1.4 signed sources are published, but current binary publication and real PPA upgrades are deferred and unverified. See the [release guide](releases.md) for the original build links and retained baselines.

## Live token and client acceptance

The only enabled asset is test EQTY on Base Sepolia, chain 84532, contract `0x24159513a74ca294f5367764557438d318eb7ffe`, with 18 decimals. It is not native ETH or gas. Current reward/work values and limits are recorded in the [launch policy](launch-policy.md) and advertised by the [asset API](https://faucet.eqty.me/api/v1/assets).

An independently published Rust-library flow and an installed Homebrew CLI flow each received 10 test EQTY on the public service. The finalized receipts, expected ERC-20 Transfer events and historical recipient balance deltas were checked:

- Library acceptance: [transaction](https://sepolia.basescan.org/tx/0xb607d9454c03e87a5f16b1a18a70ace004c676b1fd5f0291ac69e4a823ad86cd), signer nonce 1.
- CLI acceptance: [transaction](https://sepolia.basescan.org/tx/0x4b787d59bfd5c9050d31e84f220a38d1443e6091a2b31326e4f518fcf8947f78), signer nonce 2.

These payments were made during 0.1.3 public acceptance. The 0.1.4 upgrade preserved both settled payments and their accounting. The registry-only 0.1.4 SDK and actual Homebrew-upgraded 0.1.4 CLI then independently resumed those real sessions and each earned one additional 0.25-EQTY proof under explicit one-thread/60-second limits. No recipient private key was used. Pending/reconciling payments were not reported as received before confirmation.

## Recovery, operation and page checks

Executed PostgreSQL tests cover concurrent/retried proof credit, authentication, immutable quotes, reservation boundaries and transaction rollback. Six actual local-EVM payout tests cover uncertainty, restart, replacement/reorg and nonce/accounting safety. Production settled-payment restart preserved both jobs, nonces, transactions and balances. A coherent encrypted recovery set was decrypted and restored into an isolated database with complete schema/data equality; a current post-upgrade encrypted set includes the settled payments and subsequent credit. No real pending-state production restart or destructive restore over the live database is claimed.

The faucet and Hub deploy independently on the existing VPS behind Caddy in the private infrastructure repository. Faucet upgrade checks preserved the Hub, proxy and PostgreSQL container identities. Operational pause/resume, resource limits, migration and rollback procedures are documented in the [deployment](deployment.md) and [payout](payouts.md) guides.

The deployed page, canonical skill and machine-readable resources were checked against released source bytes. Live browser checks covered 320/390/1440-pixel layouts, all eight clipboard controls, keyboard navigation, refresh, failed-fetch policy clearing and recovery. No browser claim flow, captcha, wallet connection or browser miner is present. The [status](https://faucet.eqty.me/api/v1/status) and [readiness](https://faucet.eqty.me/api/v1/health/ready) endpoints were checked after deployment.

The approved pilot remains 0.25 EQTY/proof at difficulty 4,400,000, with 10 EQTY minimum/automatic/maximum payout, global issuance 100/hour and 1,000/day, liability ceiling 1,000 EQTY and native gas allocation 0.02 ETH/day. Exact live operator policies were compared with the approved settings. Native testnet token distribution remains a separate later extension.

## Native ETH acceptance, 6 December 2026

The v0.2.0 client and service at source `1138eb4d6aa9468d5fdb6174f71859a8e757f4f1` completed real HashWX work through the private production API and paid 0.01 Base Sepolia ETH to owned recipient `0xdefc81afd2653ddf26f553d057dda05362f7b817`. The dedicated signer is `0xb32533ab041a9829b570ceeb86ec0617939f3b89`, funded with a separate 0.1 ETH seed from the existing testnet treasury.

The client recovered the same session and an already accepted uncertain proof after a private SSH tunnel failure. Forty accepted proofs produced exactly 0.01 ETH in total credit, one payout and nonce 0. [Transaction 0xacbc390b...](https://sepolia.basescan.org/tx/0xacbc390bab6b5a42f4bac59ee6de15649052448539a38c9e3c06a73235b08385) was canonical and finalized at block 68,167,656. Independent public RPC checks verified sender, recipient, value, nonce, empty input, receipt status, canonical block and finalized coverage. Actual execution, L1 and operator fees totalled 630,011,191,163 wei and matched the durable settlement. The recipient's finalized native balance was 0.01 ETH.

A production pg_dump restored into an isolated temporary database preserved one settlement, one nonce, confirmed credit and zero remaining principal/gas liabilities. The original signer, challenge key and policy passed restored identity checks through an operator-only command; no recovery worker was started. Both encrypted new-signer and full new-configuration archives were decrypted in memory and matched the originals after the operator unlocked GPG.

Faucet PR #22, channel PR #23 and infra PR #4 are merged. Release v0.2.0 and its four crates are published; public Homebrew and Scoop installation/upgrade checks passed. Native public activation is held for the v0.2.1 correction to the embedded agent guidance. Payment logic and approved economics are unchanged by that correction. FundingVault application #149 requests 10 Sepolia ETH/month and remains pending; no grant receipt is claimed.


## Joint reward release 0.3.0, 6 December 2026

Source `f8a1d12a5bf29f48ef2320389e5783a84de2d0e5` is deployed with protocol v3. A real foreground run accepted exactly 40 proofs through one solver, earning 0.01 Base Sepolia ETH and 10 test EQTY in the same session. Both automatic payouts reached canonical finalized success and settled as paid, with no pending payouts:

- Native ETH: [0x946fc9b518ceddf69c7437549bd9447ee0b56b41cd8dfa78479c1eec192391b3](https://sepolia.basescan.org/tx/0x946fc9b518ceddf69c7437549bd9447ee0b56b41cd8dfa78479c1eec192391b3), signer nonce 1, native value 0.01 ETH, empty input.
- EQTY: [0x26f3590f511edfbce1a1b5666b82384caf9297424bc616ee6bae901152926217](https://sepolia.basescan.org/tx/0x26f3590f511edfbce1a1b5666b82384caf9297424bc616ee6bae901152926217), signer nonce 6, expected token contract and Transfer of 10 EQTY.

Independent public RPC checks verified chain 84532, both senders, the owned recipient, amounts, canonical block hashes and finalized coverage. The service retained separate signer/nonce state. Before cutover, both legacy ledgers were imported with every table fingerprint and sequence state matched; reverse export was rehearsed. After the real payouts, all three schemas were dumped and restored into another isolated database, matching every table/sequence, including raw transactions and nonce allocations. The production process restarted and retained paid balances; encrypted backup recovery matched its source SHA256. Hub health remained OK.

The approved page was inspected on desktop and mobile before deployment. Public HTTPS serves the approved copy, both policies and protocol-v3 build/status. All native release builds, actual package tests, OIDC crate publication and real Homebrew/Scoop public installations/upgrades passed. Ubuntu 24.04 and 26.04 amd64 binaries are published; actual signed APT installation, matching source identity and installed-CLI tests passed in runs 47710812455 and 47710815652. The release guide links all public channel evidence.
