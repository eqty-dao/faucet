# Third-party notices

The Rust application code is MIT licensed. Its HashWX dependency is separately licensed LGPL-3.0-or-later, copyright 2020-2026 tevador.

- Repository and commit: https://github.com/tevador/hashwx/tree/74b567a31276a4c5d7cb232a5b7639467f49f961.
- Unmodified imported files: `crates/pow/vendor/hashwx/src`, `include`, `CMakeLists.txt`, `README.md`, `LICENSE`.
- License texts: `crates/pow/vendor/hashwx/LICENSE` (LGPL-3.0) and `COPYING` (GPL-3.0).
- Pin and import metadata: `crates/pow/vendor/hashwx/UPSTREAM`.

The PoW crate statically links the native dependency. Releases must carry these notices and both license texts, along with exact corresponding source and application build material sufficient to rebuild/relink the combined executable with a modified HashWX. The release workflow and package-manager manifests must preserve access to that source for each binary version. Rust dependencies retain their own licenses recorded by Cargo; release packaging must include the complete dependency notice/source inventory required by their licenses.

The explanation page embeds the Apple and Linux silhouettes from [Simple Icons](https://github.com/simple-icons/simple-icons), whose icon artwork is distributed under [CC0](https://github.com/simple-icons/simple-icons/blob/develop/LICENSE.md). Platform marks identify compatibility; their respective trademark owners retain their rights.
