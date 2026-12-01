# EQTY Faucet Rust client

Reusable async client for the headless test-EQTY faucet. The library owns session preparation, foreground CPU workers, bounded mining, exact-proof recovery, credit queries, durable payout intents and bounded confirmation tracking. The CLI is a thin consumer of this same flow.

Use `FaucetClient::open`, `prepare`, then `mine` with explicit `MiningOptions`, a `CancellationToken` and an event callback. Keep one private state directory per endpoint/recipient. `status`, `payout` and `track_payout` reuse the same authenticated session. Do not log `SavedState` or its bearer credential.

See `examples/bounded.rs` and the [client guide](https://github.com/eqty-dao/faucet/blob/main/docs/client.md) for full examples, JSON events, state protections and limits. The optional `test-support` feature is an in-memory loopback fixture with simulated payouts, not a production service.

Rust 1.97 or newer and a C11 compiler are required. The native HashWX dependency has separate LGPL-3.0-or-later obligations; application code is MIT licensed. See the [third-party notices](https://github.com/eqty-dao/faucet/blob/main/docs/third-party.md).

Check [public service status](https://faucet.eqty.me/api/v1/status) before starting CPU work and the [release guide](https://github.com/eqty-dao/faucet/blob/main/docs/releases.md) for verified package versions. V1 supports test EQTY ERC-20 on Base Sepolia, not native gas. No recipient private key, prior balance or captcha is required.
