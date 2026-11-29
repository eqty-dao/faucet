# EQTY Faucet CPU proof of work

Rust ownership wrapper and solver/verifier for pinned HashWX challenge work. Each native solver context belongs to one thread. Challenges bind session, recipient, network, token and immutable reward/work policy.

The package includes the pinned native C source and builds it with a C11 compiler through `cc`; no Git download or CMake installation is needed. Rust 1.97 or newer is required. Supported/tested native targets are Linux/macOS x64 and ARM64, and Windows x64 MSVC. Windows ARM64 is deferred.

The Rust wrapper is MIT licensed; vendored HashWX is LGPL-3.0-or-later. Its full license texts and upstream pin are included under `vendor/hashwx/`. Statically linked distributions must provide the notices and exact corresponding source/build material needed to rebuild/relink with modified HashWX. See the [third-party notices](https://github.com/eqty-dao/faucet/blob/main/docs/third-party.md) and [algorithm research](https://github.com/eqty-dao/faucet/blob/main/docs/research/hashwx.md).
