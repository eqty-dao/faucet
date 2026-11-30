Client preview of the headless EQTY faucet CLI and Rust library. The public faucet service is not available yet; the default endpoint cannot distribute tokens. Developers can exercise the complete client flow against the local HTTP fixture described in the client guide. Fixture balances and transactions are simulated.

Native archives cover Linux and macOS x64/ARM64, plus Windows x64 MSVC. Check `SHA256SUMS` and the GitHub build attestations. The matching source archive includes all vendored dependencies, licenses and build material for rebuilding with modified HashWX. No downloaded installation shell script is used.

Mining is explicit and foreground-only, with CPU, duration and per-run target controls. Initial asset scope is test EQTY ERC-20 on Base Sepolia. Test EQTY is not native gas. See the repository's client and release guides for usage and current package-channel availability.
