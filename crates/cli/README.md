# EQTY Faucet CLI

Foreground CPU proof-of-work client for people and AI agents. Earn small test-EQTY ERC-20 credits on Base Sepolia without a browser, captcha, social account or recipient private key. Test EQTY is not native gas.

Check [public service status](https://faucet.eqty.me/api/v1/status) before starting work. To install a published client version:

```sh
cargo install eqty-faucet --locked
eqty-faucet mine --network base-sepolia --address 0xYOUR_ADDRESS --threads 1 --amount 10
eqty-faucet status
eqty-faucet payout --wait 30s
```

Source installation requires Rust 1.97 or newer and a C11 compiler (MSVC build tools on Windows). The workspace/release toolchain is pinned to Rust 1.97.1. No downloaded installation shell script is used.

Normal terminals show readable balances and live progress. Agents and redirected output automatically receive JSON; use `--json` or `--human` to override. `NO_COLOR` and `TERM=dumb` are respected.

Mining is explicit and foreground-only. One thread is the default. `--amount` counts newly earned test EQTY in this invocation; combine it with a duration for an additional time bound. `--until` remains a compatibility alias. Specify an amount or a duration; there is no implicit five-minute run. Targets can span several automatic payouts; sub-minimum credit remains saved and pending transfers still need confirmation. Session state and unfinished requests survive interruption. Pending payouts are never reported as confirmed.

See the [client guide](https://github.com/eqty-dao/faucet/blob/main/docs/client.md) for the local test fixture, private state directories, JSON events and exit codes. For binary distribution, follow the [release guide](https://github.com/eqty-dao/faucet/blob/main/docs/releases.md) and [third-party notices](https://github.com/eqty-dao/faucet/blob/main/docs/third-party.md), including LGPL-3.0-or-later HashWX source/relinking obligations.
