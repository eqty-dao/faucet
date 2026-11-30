# CPU proof-of-work decision

Date: 2026-11-29
Question: can the preferred HashWX algorithm support a native, headless faucet client on Linux, macOS and Windows with cheap verification?

## Source evidence

- Upstream: https://github.com/tevador/hashwx, pinned commit `74b567a31276a4c5d7cb232a5b7639467f49f961`.
- README describes rotating the generated function every 463 nonces and reports CPU/GPU benchmarks. Those GPU numbers are the author's measurements, not an independent measurement by EQTY.
- `src/compiler.h` supplies native x86-64 and ARM64 backends. `src/virtual_memory.c` includes Windows allocation/protection paths.
- `.github/workflows/build_and_test.yml` tests native builds on Linux/macOS and MSVC/MinGW Windows. Our own CI must still verify our pinned wrapper and protocol on all supported targets.
- `include/hashwx.h` exposes a small C interface. `CMakeLists.txt` enumerates ten library translation units, reproduced in `crates/pow/build.rs` via the Rust `cc` build dependency. No user-installed CMake is needed for source builds; a C11 compiler is needed.
- Upstream tests provide independent known outputs for two seeds and multiple nonce sizes. Our wrapper checks both the interpreter and the native compiler against them.

## Decision

Use pinned, unmodified HashWX source as the v1 candidate, with a small Rust FFI ownership wrapper. Never share its context across worker threads. Production verification recomputes the hash rather than trusting client-reported work. Fail explicitly if native compilation is unavailable; do not silently substitute a different hash or change its work/reward ratio.

The complete library source, original license and pin are included in `crates/pow/vendor/hashwx`. Keeping it inside the PoW crate supports source archives and eventual crates.io packaging without build-time Git downloads.

## Measured evidence

Local release build, ARM64 macOS, Rust 1.97.1, one worker, 100,000 nonce attempts including seed regeneration every 463 attempts:

- Approximately 533,355 attempts/second.
- Approximately 8.17 microseconds per fresh native verification, averaged over 1,000 valid proofs.
- Upstream vectors and protocol vectors pass in both modes; tamper and forged-result tests pass.

Reproduce with `cargo run --release --locked -p eqty-faucet-pow --example benchmark`. This is a development-host snapshot, not a guaranteed user speed or a final reward calibration. The five-platform CI matrix executes the same tests and benchmark and records each runner's output.

## Distribution obligations and remaining gates

HashWX is LGPL-3.0-or-later. Its source and headers retain their notices; the PoW package declares the combined license, and we include upstream LGPL and GPL texts. Binary release work must supply the exact corresponding source/application build material and license notices, and verify that a user can rebuild/relink with a modified HashWX. No binary release is authorized by this baseline alone. See [third-party notices](../third-party.md).

Before marking the baseline complete: inspect the actual CI results for Linux x86-64/ARM64, macOS ARM64/x86-64 and Windows x86-64. No independent GPU benchmark has been run. Numeric reward, difficulty, issuance and payout settings remain operator launch inputs, to be calibrated using recorded CPU work and funded inventory. There is no claim of equal CPU performance, guaranteed GPU exclusion or proven economic unprofitability.

## Launch calibration policy

Before public launch the operator selects a reference CPU from the recorded matrix, a small target CPU-time per accepted proof, a tiny reward in token base units, and funded issuance/payout budgets. Compute initial difficulty as `ceil(reference_attempts_per_second * target_seconds_per_proof)`, clamped to the protocol range; confirm observed mean over many proofs because individual search times are random. Record expected CPU seconds per token, compare representative slow and fast CPUs, and check that the advertised payout threshold is achievable within an explicit bounded agent run. Test fixtures use easy difficulty for repeatability and are never production defaults. No client speed report adjusts difficulty. If the configured economics have not been approved and funded, the production service must refuse new challenges rather than invent defaults.
