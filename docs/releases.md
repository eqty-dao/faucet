# Client release delivery

This guide covers client preview delivery. The public faucet service is still in development. Check [GitHub Releases](https://github.com/eqty-dao/faucet/releases) for published client versions and complete the channel gates below before advertising installation commands as working.

## Archives and source identity

The `Client packages` workflow rehearses on pull requests or manual dispatch. A version tag runs the same preparation, native build, tests, extraction and packaged-CLI tests. Tag publication additionally requires that the tagged revision is already on `main` and that the tag equals the workspace version. Native targets are Linux x64/ARM64, macOS x64/ARM64, and Windows x64 MSVC. Linux archives are built on Ubuntu 24.04; macOS builds are tested on macOS 15. Windows ARM64 is deferred.

`scripts/release.py source` snapshots a clean committed checkout and vendors every Cargo dependency. The source archive carries `Cargo.lock`, pinned toolchain, build scripts, all dependency source/licenses, and a dependency inventory. Native jobs build and test offline from this exact archive. They package the executable, application/HashWX license texts, notices, inventory, build identity, and the exact corresponding-source URL/hash. Users can replace HashWX and rebuild/relink the application without a project signing key.

The packaged binary itself runs the CLI HTTP integration tests after extraction. Metadata generation rejects missing targets, mixed revisions, mismatched versions or wrong source hashes. It emits `SHA256SUMS`, `release.json`, `Formula/eqty-faucet.rb` and `bucket/eqty-faucet.json` from those tested archives. Versioned source and binaries are release assets together; do not delete corresponding-source assets while distributing binaries.

Windows release builds explicitly use Rust's supported `crt-static` target feature for both Rust and native C dependencies. The native vectors and CLI tests use that build mode, and MSVC `dumpbin` checks that the resulting executable does not import a separately installed Visual C++ runtime. This keeps Scoop installation per-user without a redistributable installer. The build flag is recorded in BUILD-INFO.json. See [Rust's runtime linkage documentation](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes).

Release actions and Ubuntu build images are pinned by digest/commit. Tag runs attest source, binaries and channel metadata with GitHub's provenance action. Before publishing, the workflow verifies each archive's checksum, provenance signer workflow, source revision, tag and hosted-runner identity. It creates a draft release, checks uploaded filenames, then publishes. A partial failure leaves the release for explicit reconciliation; do not overwrite versioned assets or move a published tag. Pull-request rehearsals use GitHub's merge revision; inspect BUILD-INFO.json for the exact source identity.

Configure a protected `client-release` GitHub environment and tag protections before the first public tag. The repository currently has no channel publishing secrets or variables configured. GitHub release uploads and provenance use the workflow's scoped `GITHUB_TOKEN`/OIDC, not a stored personal token.

## Homebrew and Scoop

Keep the generated `Formula/eqty-faucet.rb` and `bucket/eqty-faucet.json` in this monorepo. Once a release is published, review the release-generated files and commit them to these paths on `main`. That metadata commit points to the original tested source revision in `release.json`; it does not rebuild the binaries. Never insert placeholder checksums or expose manifests before their immutable archive URLs exist.

Homebrew can use this monorepo through an explicit remote URL; no separate `homebrew-*` repository is needed. After publishing and committing the formula:

```sh
brew tap eqty-dao/faucet https://github.com/eqty-dao/faucet.git
brew install eqty-dao/faucet/eqty-faucet
brew upgrade eqty-dao/faucet/eqty-faucet
```

After publishing and committing the Scoop manifest:

```powershell
scoop bucket add eqty https://github.com/eqty-dao/faucet.git
scoop install eqty/eqty-faucet
scoop update eqty-faucet
```

Both definitions download immutable versioned native archives and check their SHA256. They have no installation shell script, installer hook, privilege escalation, daemon or automatic mining. The user's package manager must already be installed. Validate installation, version, bounded mining against the local fixture, license/source accessibility and upgrades on each channel before marking this story complete.

The workflow also installs generated formula/bucket test copies on native macOS and Windows runners. These copies retain the archive checksums and serve the actual tested archive over loopback. Homebrew and a pinned Scoop source checkout perform normal installation; the installed executable then runs the CLI HTTP integration tests. This verifies package-manager behavior before publication, while actual GitHub release URLs and public-channel upgrades remain separate live gates.

Official references: [Homebrew taps](https://docs.brew.sh/Taps), [Homebrew tap maintenance](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap), [Scoop buckets](https://github.com/ScoopInstaller/Scoop/wiki/Buckets/), [GitHub attestation verification](https://cli.github.com/manual/gh_attestation_verify).

## Ubuntu source packages

The PPA source build supports Ubuntu 24.04 (`noble`) and 26.04 (`resolute`), amd64 and arm64. Both archives provide Rust/Cargo 1.97.1; this was verified through `apt-cache policy` in the pinned Ubuntu containers on 2026-11-29. The older [general Rust availability table](https://ubuntu.com/developers/docs/reference/availability/rust/) omits these recent backports; [the actual package index](https://packages.ubuntu.com/rustc) and container APT metadata confirm them.

`packaging/debian/` contains the source packaging templates. Build rules call `/usr/bin/cargo-1.97` and `/usr/bin/rustc-1.97`, compile/test offline against the vendored tree, and include dependency notices with the installed binary. CI prepares unsigned fixture packages for both series/architectures, builds source and binaries, installs via APT, and runs the actual installed CLI against the HTTP fixture. Its `ci@example.invalid` maintainer is exclusively a test fixture, never a public upload identity.

For publication, download and verify the release's exact source archive, then prepare each series with the actual registered maintainer:

```sh
python3 scripts/debian-source.py prepare --source eqty-faucet-VERSION-source.tar.gz --output ppa-noble --series noble --maintainer 'YOUR NAME <YOUR REGISTERED EMAIL>'
cd ppa-noble/eqty-faucet-VERSION
dpkg-buildpackage -S -us -uc
```

Use the same process with `--series resolute` and a separate output directory. Install the declared Build-Depends before invoking `dpkg-buildpackage`. It requires Python 3.12+, not a downloaded installation script. The generated `.orig.tar.gz` is byte-for-byte the same tested corresponding-source archive, under Debian's required filename.

After the owner/PPA, imported signing key, upload transport and Launchpad permissions are confirmed, sign the generated source changes with `debsign -kKEY_FINGERPRINT PATH_TO_SOURCE.changes`, then upload with `dput ppa:OWNER/ARCHIVE PATH_TO_SOURCE.changes`. These are manual authenticated publisher steps; no signing key is placed in a build archive. Inspect accepted signatures and both Launchpad build records, then verify APT installation/upgrade and `apt-get source eqty-faucet` from the actual PPA. Source retrieval requires the PPA's `deb-src` entry to be enabled. Do not advertise an uncreated PPA or treat local `.deb` installation as proof of PPA publication.

See [Launchpad's source-package instructions](https://ubuntu.com/docs/launchpad/user/how-to/packaging/build-deb-packages-in-launchpad/) for signing-key/account setup.

## Remaining publication gates

- Validate signed Debian source uploads for a confirmed Launchpad owner/PPA. Verify native amd64/arm64 Launchpad builds and actual PPA installation/upgrade.
- Publish `eqty-faucet-protocol`, `eqty-faucet-pow`, `eqty-faucet-client`, then the `eqty-faucet` CLI crate in dependency order. All four names returned unregistered from crates.io on 2026-11-29; this does not reserve them. Registry authentication/trusted publishing and account ownership still need to be configured and verified. Dry-run dependency resolution requires already published dependencies; do not bypass it with altered manifests.
- Publish the tested GitHub Release and commit its generated channel definitions; test Homebrew and Scoop installation and upgrades against the actual release URLs.
- Keep final live service receipt verification in EQFAUCET-6. Releasing a client does not prove a funded faucet exists.
