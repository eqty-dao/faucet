# EQTY Faucet

A headless CPU proof-of-work faucet for people and AI agents, promoting EQTY.

**Check [public status](https://faucet.eqty.me/api/v1/status) before starting work.** Issuance can pause when capacity, treasury backing or network health is insufficient. Deployment and acceptance gates are documented in the [deployment guide](docs/deployment.md).

The faucet supports **testnet EQTY ERC-20 and native ETH on Base Sepolia**. EQTY is the default; select ETH explicitly for gas. Availability and balances are separate for each asset.

Components:

- Rust service with persistent credit accounting and recoverable ERC-20 payouts.
- Rust client library and `eqty-faucet` CLI with the public endpoint built in.
- Agent skill for bounded headless use.
- Explanation, installation and status page at `https://faucet.eqty.me`.

Read the [specification](spec.md) and [delivery tickets](docs/tickets.md).

Proof-of-work is an abuse-control mechanism only. There is no revenue mining, captcha, social login or recipient private-key requirement.

## Development

Rust 1.97.1 and a C11 compiler are required. The workspace includes the pinned HashWX C source; no build-time Git download or separate CMake installation is needed.

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo run --release --locked -p eqty-faucet-pow --example benchmark
```

See the [protocol contract](docs/protocol.md), [OpenAPI document](docs/openapi.json), [CPU PoW research](docs/research/hashwx.md) and [third-party notices](docs/third-party.md).

Implementation order is EQFAUCET-1, EQFAUCET-4, EQFAUCET-7, EQFAUCET-2, EQFAUCET-3, EQFAUCET-5, EQFAUCET-6. See the [client guide](docs/client.md) for bounded CLI/library use and a runnable local fixture, and the [service guide](docs/service.md) for the PostgreSQL-backed API and accounting. The service starts with issuance paused; its RPC worker verifies treasury backing and reconciles recoverable payouts. [Operator instructions](docs/payouts.md) cover dedicated funding and recovery. The [agent skill](skills/eqty-faucet/SKILL.md) and buildless explanation page are served by the Rust service at `/skill.md` and `/`. Their availability/policy view comes from the same API. Public live-token, restart/restore and browser acceptance are recorded in [pilot acceptance](docs/acceptance.md). The 0.1.5 service, library/CLI, Homebrew/Scoop channels, skill and page are available; the remaining Launchpad/PPA follow-up was explicitly deferred by the operator.

## Native Base Sepolia ETH

Use `eqty-faucet --asset eth mine --address 0xYOUR_ADDRESS --amount 0.01` to earn gas, then `eqty-faucet --asset eth status` to check credit and payouts. EQTY remains the default. Each asset has separate policy, state and availability. See [native launch policy](docs/launch-policy.md#native-eth-pilot-approved-4-december-2026) and [FundingVault request](https://github.com/ethpandaops/fundingvault/issues/149); requested funding is not confirmed funding.
