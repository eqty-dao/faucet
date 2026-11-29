# EQTY Faucet

A headless CPU proof-of-work faucet for people and AI agents, promoting EQTY.

**Status: implementation in progress. The service, CLI and website are not released.**

The first release will distribute small amounts of **testnet EQTY ERC-20 tokens on Base Sepolia**. Native testnet ETH is a later extension. Test EQTY cannot pay gas fees.

Planned components:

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

Implementation order is EQFAUCET-1, EQFAUCET-4, EQFAUCET-7, EQFAUCET-2, EQFAUCET-3, EQFAUCET-5, EQFAUCET-6. The client is built against a local test service before the production backend. See the [client guide](docs/client.md) for bounded CLI/library use and a runnable local fixture. The production service is not implemented yet.
