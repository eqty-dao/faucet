Interactive terminals now show readable test-EQTY balances, live activity, CPU/amount/time limits and clear payout status. Agents and redirected stdout automatically receive the unchanged newline-delimited JSON events. Detection follows the letsrunit cucumber runner's environment signals and also recognizes desktop Codex. Use `--json` or `--human` to override; `NO_COLOR` and dumb terminals are supported. Human-facing website examples use automatic output selection, while the agent skill keeps explicit JSON commands.

Choose a per-run token target with `eqty-faucet mine --address ADDRESS --amount 100`. `--duration` is an optional additional time limit; duration-only runs and the `--until` compatibility alias remain supported. There is no implicit five-minute stop. Targets count newly earned test EQTY; only confirmed payouts establish receipt. Targets may span multiple automatic payouts, while sub-minimum credit remains saved.

The approved production policy raises the maximum single payout from 10 to 1,000 test EQTY (policy version 2), retaining the 10-EQTY minimum/automatic threshold and existing global issuance/gas budgets. The page and canonical agent skill use amount-based examples. Launchpad/PPA publication remains deferred.

The explanation page wraps its navigation on narrow mobile screens and links the full shared-budget policy before CPU work. The page and canonical agent skill include signed Ubuntu APT installation/upgrade commands; consult the release guide for verified public channel versions.

Ubuntu channel verification preserves authenticated public package baselines and supports real version-to-version APT upgrades with private-state and credit recovery. A same-version update is recorded separately from an upgrade.

Integrated delivery of the headless EQTY faucet CLI, Rust client library and Linux service. The service includes persistent credit accounting, recoverable ERC-20 payouts, the explanation page and canonical agent skill. Check the default endpoint's status and advertised asset policy before starting CPU work; issuance can be paused independently of service health. Public launch acceptance is a separate deployment gate. Developers can also exercise the client against the local HTTP fixture described in the client guide; fixture balances and transactions are simulated.

Native archives cover Linux and macOS x64/ARM64, plus Windows x64 MSVC. Check `SHA256SUMS` and the GitHub build attestations. The matching source archive includes all vendored dependencies, licenses and build material for rebuilding with modified HashWX. No downloaded installation shell script is used.

Mining is explicit and foreground-only, with CPU, duration and per-run target controls. Initial asset scope is test EQTY ERC-20 on Base Sepolia. Test EQTY is not native gas. See the repository's client and release guides for usage and current package-channel availability.

The Linux service image compiles offline from its exact vendored corresponding-source archive and includes that archive and dependency notices. It exposes build identity, private operator metrics and graceful shutdown. Hub, faucet and the shared HTTPS proxy deploy independently on the selected VPS. Approved initial reward and budget values are documented in `docs/launch-policy.md`; clients read current policy from the API rather than assuming release-note values.
