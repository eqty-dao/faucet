# Client release delivery

## Release 0.3.0

The [0.3.0 client release](https://github.com/eqty-dao/faucet/releases/tag/v0.3.0) is published from `f8a1d12a5bf29f48ef2320389e5783a84de2d0e5`. The [tagged client workflow](https://github.com/eqty-dao/faucet/actions/runs/47704308228) passed every native build, Ubuntu build, packaged CLI test and package-manager rehearsal, then published all four crates through OIDC. The [tagged service workflow](https://github.com/eqty-dao/faucet/actions/runs/47704308203) passed image/restore tests and deployed the same source. The [infra cutover](https://github.com/eqty-dao/infra/actions/runs/47704832499) routes all faucet protocols to the joint backend; the Hub remained healthy.

Homebrew and Scoop definitions in this update are byte-for-byte copies of the attested 0.3.0 release assets. Actual public [installation/update](https://github.com/eqty-dao/faucet/actions/runs/47706050626) and [version-to-version upgrades](https://github.com/eqty-dao/faucet/actions/runs/47706058931) passed on Apple Silicon, Intel macOS and Windows. Tagged CI now prepares unsigned Ubuntu sources with the registered maintainer; local GPG signing and upload remain operator steps. Launchpad published `0.3.0-1~noble1` and `0.3.0-1~resolute1` after successful amd64 builds [34082058](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34082058) and [34082059](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34082059). Actual signed public APT installation, exact release-source identity and installed-CLI tests passed for [Ubuntu 24.04](https://github.com/eqty-dao/faucet/actions/runs/47710812455) and [Ubuntu 26.04](https://github.com/eqty-dao/faucet/actions/runs/47710815652). Each run preserved the signed 0.3.0 baseline for a future version-to-version APT upgrade test; no cross-version PPA state upgrade is claimed from a same-version update check.

Every proof earns both rewards. Existing legacy sessions retain status and payout recovery; joint mining requires 0.3.0. Default CLI: `eqty-faucet mine --address 0xYOUR_ADDRESS`. The public page and skill match this interface.


This guide covers native client delivery. Public service availability is reported by the status API; release and deployment acceptance are separate gates. Check [GitHub Releases](https://github.com/eqty-dao/faucet/releases) for published client versions and complete the channel gates below before advertising installation commands as working.

## Archives and source identity

The `Client packages` workflow rehearses on pull requests or manual dispatch. A version tag runs the same preparation, native build, tests, extraction and packaged-CLI tests. Tag publication additionally requires that the tagged revision is already on `main` and that the tag equals the workspace version. Native targets are Linux x64/ARM64, macOS x64/ARM64, and Windows x64 MSVC. Linux archives are built on Ubuntu 24.04; macOS builds are tested on macOS 15. Windows ARM64 is deferred.

`scripts/release.py source` snapshots a clean committed checkout and vendors every Cargo dependency. The source archive carries `Cargo.lock`, pinned toolchain, build scripts, all dependency source/licenses, and a dependency inventory. Native jobs build and test offline from this exact archive. They package the executable, application/HashWX license texts, notices, inventory, build identity, and the exact corresponding-source URL/hash. Users can replace HashWX and rebuild/relink the application without a project signing key.

The packaged binary itself runs the CLI HTTP integration tests after extraction. Metadata generation rejects missing targets, mixed revisions, mismatched versions or wrong source hashes. It emits `SHA256SUMS`, `release.json`, `Formula/eqty-faucet.rb` and `bucket/eqty-faucet.json` from those tested archives. Versioned source and binaries are release assets together; do not delete corresponding-source assets while distributing binaries.

Windows release builds explicitly use Rust's supported `crt-static` target feature for both Rust and native C dependencies. The native vectors and CLI tests use that build mode, and MSVC `dumpbin` checks that the resulting executable does not import a separately installed Visual C++ runtime. This keeps Scoop installation per-user without a redistributable installer. The build flag is recorded in BUILD-INFO.json. See [Rust's runtime linkage documentation](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes).

Release actions and Ubuntu build images are pinned by digest/commit. Tag runs attest source, binaries and channel metadata with GitHub's provenance action. Before publishing, the workflow verifies each archive's checksum, provenance signer workflow, source revision, tag and hosted-runner identity. It creates a draft release, checks uploaded filenames, then publishes. A partial failure leaves the release for explicit reconciliation; do not overwrite versioned assets or move a published tag. Pull-request rehearsals use GitHub's merge revision; inspect BUILD-INFO.json for the exact source identity.

Configure a protected `client-release` GitHub environment and tag protections before the first public tag. GitHub publication does not require channel publishing secrets or variables. GitHub release uploads and provenance use the workflow's scoped `GITHUB_TOKEN`/OIDC, not a stored personal token.

## Crates.io trusted publishing

After the tagged GitHub release succeeds, the `crates` job in `release.yml` publishes `eqty-faucet-protocol`, `eqty-faucet-pow`, `eqty-faucet-client`, then `eqty-faucet`. It uses the exact clean tagged revision and the pinned Rust toolchain. Pull requests, branch pushes and manual rehearsals cannot invoke this job. The service remains container-only.

Before the next release, a crate owner must open **Settings → Trusted Publishing → Add → GitHub** for each existing crate:

- [eqty-faucet-protocol](https://crates.io/crates/eqty-faucet-protocol/settings)
- [eqty-faucet-pow](https://crates.io/crates/eqty-faucet-pow/settings)
- [eqty-faucet-client](https://crates.io/crates/eqty-faucet-client/settings)
- [eqty-faucet](https://crates.io/crates/eqty-faucet/settings)

Use the same values for all four:

| Field | Value |
| --- | --- |
| Repository owner | `eqty-dao` |
| Repository name | `faucet` |
| Workflow filename | `release.yml` |
| Environment name | `client-release` |

The workflow filename is just `release.yml`, without `.github/workflows/`. The environment must match exactly even though crates.io labels the field optional. Keep the existing GitHub `client-release` environment and tag protection rules. No permanent crates.io API token or GitHub registry secret is required: the pinned `rust-lang/crates-io-auth-action` exchanges the job's OIDC identity for a short-lived token and revokes it at job completion. See the [official configuration guide](https://crates.io/docs/trusted-publishing).

Each crate upload happens once per job attempt. Successful uploads are checked against the public registry checksum, package name/version and clean VCS source revision/path. On a partial failure, reconcile the registry state and rerun only the `crates` job. It verifies all existing versions before uploading anything, skips versions with matching identity, and fails on mismatches, yanked versions or registry errors. An unsuccessful upload is never blindly retried within the job. The GitHub release can already be public if crate publication fails; do not move its tag or overwrite its assets.

This applies to new tags containing the workflow change. Rerunning an older tag such as `v0.1.6` uses its original workflow and will not add this job. No old tag is modified or retroactively published by this change. A successful real OIDC publication can only be verified after all four trusted publishers are configured and a new release is made.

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

After publishing the next release and committing its generated metadata, run `gh workflow run public-channels.yml --field channel=upgrade`. On native macOS ARM64/Intel and Windows, this selects the immutable public metadata for `0.1.0`, installs that actual release, returns the tap/bucket to current `main` and performs the package manager's normal upgrade. It checks both executable versions and runs the opt-in integration test that mines with the old executable, resumes the same private state with the new executable, earns additional credit and requests one simulated payout. Old installed executables are retained for this check; production mining is never started. Do not run this mode before the newer immutable assets and current metadata exist.

Official references: [Homebrew taps](https://docs.brew.sh/Taps), [Homebrew tap maintenance](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap), [Scoop buckets](https://github.com/ScoopInstaller/Scoop/wiki/Buckets/), [GitHub attestation verification](https://cli.github.com/manual/gh_attestation_verify).

## Ubuntu source packages

The PPA source build supports Ubuntu 24.04 (`noble`) and 26.04 (`resolute`), amd64 only. Both archives provide Rust/Cargo 1.97.1; this was verified through `apt-cache policy` in the pinned Ubuntu containers on 2026-11-29. The older [general Rust availability table](https://ubuntu.com/developers/docs/reference/availability/rust/) omits these recent backports; [the actual package index](https://packages.ubuntu.com/rustc) and container APT metadata confirm them.

`packaging/debian/` contains the source packaging templates. Build rules call `/usr/bin/cargo-1.97` and `/usr/bin/rustc-1.97`, compile/test offline against the vendored tree, and include dependency notices with the installed binary. CI prepares unsigned fixture packages for both Ubuntu series, builds source and binaries, installs via APT, and runs the actual installed CLI against the HTTP fixture. Its `ci@example.invalid` maintainer is exclusively a test fixture, never a public upload identity.

For publication, download and verify the release's exact source archive, then prepare each series with the actual registered maintainer:

```sh
python3 scripts/debian-source.py prepare --source eqty-faucet-VERSION-source.tar.gz --output ppa-noble --series noble --maintainer 'YOUR NAME <YOUR REGISTERED EMAIL>'
cd ppa-noble/eqty-faucet-VERSION
dpkg-buildpackage -S -us -uc
```

Use the same process with `--series resolute` and a separate output directory. Install the declared Build-Depends before invoking `dpkg-buildpackage`. It requires Python 3.12+, not a downloaded installation script. The generated `.orig.tar.gz` is byte-for-byte the same tested corresponding-source archive, under Debian's required filename.

Packaging-only corrections use a higher Debian revision, without replacing the client release or its immutable source. From the reviewed packaging checkout, add `--debian-revision 2 --packaging-directory packaging/debian` to `prepare`. The selected templates become the separate `debian/` wrapper; archived upstream files and the `.orig.tar.gz` stay unchanged. Review and sign the new `.dsc`, `.buildinfo` and `.changes` files normally. Never reuse an uploaded package version. Revision 2 adds `ca-certificates` to Build-Depends: the client tests construct the platform TLS verifier even for loopback HTTP and require the system trust store at build time. CI removes the incidental bootstrap CA package, requires dependency checking to reject its absence, then installs the declared build dependencies and runs the full build/tests.

After the owner/PPA, imported signing key, upload transport and Launchpad permissions are confirmed, sign the generated source changes with `debsign -kKEY_FINGERPRINT PATH_TO_SOURCE.changes`, then upload with `dput ppa:OWNER/ARCHIVE PATH_TO_SOURCE.changes`. These are manual authenticated publisher steps; no signing key is placed in a build archive. Inspect accepted signatures and both Launchpad build records, then verify APT installation/upgrade and `apt-get source eqty-faucet` from the actual PPA. Source retrieval requires the PPA's `deb-src` entry to be enabled. Do not advertise an uncreated PPA or treat local `.deb` installation as proof of PPA publication.

After Launchpad publishes the package indexes, verify each series through native amd64 CI:

```sh
gh workflow run public-channels.yml --field channel=ppa --field ubuntu_series=noble --field debian_revision=1
gh workflow run public-channels.yml --field channel=ppa --field ubuntu_series=resolute --field debian_revision=1
```

This reads the public archive key from Launchpad and requires its pinned fingerprint, installs through normal signed APT, runs the initial-version update check, retrieves the signed source package, compares its complete orig archive and source identity with the GitHub release, and tests the actual PPA-installed CLI against the local HTTP fixture. Unpublished indexes, unavailable packages or failed signature checks fail the job. It does not retry Launchpad builds or disable APT verification. The package version is pinned to the current client version and the explicitly selected Debian revision for the selected series; the input defaults to revision 1 for a new upstream release.

A same-version update is not an upgrade test. Each successful PPA run preserves an artifact named `eqty-faucet-ppa-baseline-SERIES`: the original signed `InRelease`, authenticated amd64 indexes and the exact public package. `scripts/ppa-baseline.py` verifies the archive key, signature and SHA256 chain before capture or reuse. The snapshot retains normal by-hash paths and original metadata; no publisher key, regenerated signature or relaxed APT trust setting is involved.

For the next published version, add `--field ppa_previous_run=PREVIOUS_SUCCESSFUL_RUN_ID` using a prior run for that same Ubuntu series. The workflow downloads that immutable artifact, installs the older package through normal signed APT from the retained snapshot, removes the temporary snapshot source, and upgrades through the live PPA. It retains the old executable and exercises private-state/credit recovery across the actual old/new CLI versions. Both versions must differ and the baseline must be older. Artifacts expire after 30 days; preserve a valid baseline before publication of a new version supersedes the older index. A successful snapshot installation alone does not establish that the newer public package is available or that an upgrade passed.

See [Launchpad's source-package instructions](https://ubuntu.com/docs/launchpad/user/how-to/packaging/build-deb-packages-in-launchpad/) for signing-key/account setup.

## Current paired release

Version `0.1.4` is published from source revision `bd2fdecfbfa2653b20a0ee012dfac14f48c2db97`. The [tagged client workflow](https://github.com/eqty-dao/faucet/actions/runs/46654520640) passed all native builds, packaged-CLI tests, Ubuntu package builds and package-manager rehearsals. The [tagged service workflow](https://github.com/eqty-dao/faucet/actions/runs/46654520600) tested and deployed the same revision. The source archive SHA256 is `23b89ee59444cf10b4142905abdbc5b9a8cbef80300e6cf3cb977d3490db84e3`, byte-for-byte identical in the public client release and deployed service image. All four public Rust crates are available at 0.1.4 with matching registry checksums and clean VCS identity.

The committed Homebrew and Scoop definitions are exact attested copies from this release. Actual public [0.1.4 installation/update](https://github.com/eqty-dao/faucet/actions/runs/46660508068) and [0.1.0-to-0.1.4 upgrades](https://github.com/eqty-dao/faucet/actions/runs/46660620239) passed on macOS ARM64, macOS Intel and Windows x64, including private-state and credit recovery.

Launchpad publishes the signed 0.1.4 sources for both Ubuntu series. All six public files, including the signed descriptors, Debian wrappers and orig archives, match the reviewed uploads and the exact GitHub/deployed corresponding source. The [Ubuntu 24.04 build](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34045029) and [Ubuntu 26.04 build](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34045030) track the remaining binary work. Binary publication and actual 0.1.3-to-0.1.4 signed PPA upgrades remain open; the verified 0.1.3 evidence is retained below.

## Previous integrated release

Version `0.1.3` is published from source revision `d59a54447cf56b197be4f9ce4cc58a493322e848`. The complete [tagged client workflow](https://github.com/eqty-dao/faucet/actions/runs/46602878692) passed and published the native archives, source, checksums and signed provenance. The source archive SHA256 is `2af30c0a63715a255a0fce2b43b04547b7fc3a9cba19c51104cc7644e55aab04`, identical to the corresponding-source archive inside the deployed 0.1.3 service image. All four public Rust crates are available at 0.1.3 with matching registry checksums and clean VCS identity.

The 0.1.3 Homebrew and Scoop definitions were exact attested copies from that release. Actual public [installation/update](https://github.com/eqty-dao/faucet/actions/runs/46634971839) and [version-to-version upgrade](https://github.com/eqty-dao/faucet/actions/runs/46634975090) succeeded on macOS ARM64, macOS Intel and Windows x64. Native Launchpad builds for [Ubuntu 24.04](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34039025) and [Ubuntu 26.04](https://launchpad.net/~arnolddaniels/+archive/ubuntu/eqty-faucet/+build/34039031) succeeded. Actual signed public APT installation, complete source identity and installed-CLI tests passed for [Ubuntu 24.04](https://github.com/eqty-dao/faucet/actions/runs/46648719064) and [Ubuntu 26.04](https://github.com/eqty-dao/faucet/actions/runs/46648726205). Each run preserved the original authenticated 0.1.3 package snapshot for the next version-to-version upgrade check. Version 0.1.2's incomplete client release was canceled; its tag and already-published protocol/PoW crates remain unchanged.

## Published client preview

Version `0.1.1` was published from source revision `bcc861bb04e0f0a90ff507e939befbec77c39fd1`. [Release run 46386040077](https://github.com/eqty-dao/faucet/actions/runs/46386040077) passed all native, Ubuntu and package-manager rehearsal jobs and published the immutable archives and provenance. The protocol, PoW, client and CLI crates are available on crates.io at `0.1.1`. This patch includes deterministic interrupted-proof recovery coverage and explicit cross-version upgrade verification. The immutable `0.1.0` release remains the upgrade baseline.

The committed Homebrew formula and Scoop manifest are exact copies of the release assets. The `Public client channels` workflow verifies that identity and the corresponding-source provenance, installs from the public repository/release URLs, runs the package manager's update command, and tests the installed executable against the local HTTP fixture. An update check at the initial version does not establish an upgrade between distinct released versions.

The Ubuntu publisher is `arnolddaniels`, PPA `eqty-faucet`, signing fingerprint `9978542B2614034B6E6CA7E3C8C9D050397FF6A6`. Publisher email is `arnold@jasny.net`. Use `dput ppa:arnolddaniels/eqty-faucet PATH_TO_SOURCE.changes` after signing. The private key stays with the publisher; it is not uploaded to GitHub or a container. The current 0.1.4 PPA binaries and real upgrades remain unverified; the verified 0.1.3 channel evidence above remains valid.

## Deferred Launchpad follow-up

On 2026-12-01 the operator explicitly deferred Launchpad as a launch prerequisite. The remaining work stays in EQFAUCET-7: wait for the original 0.1.4 builds to publish and execute actual 0.1.3-to-0.1.4 public PPA upgrades for both Ubuntu series using the authenticated baselines above. No 0.1.4 PPA publication or upgrade success is claimed. Initial 0.1.3 signed installation/source/CLI acceptance is complete, and the 0.1.4 native Linux archives remain available independently.

The Rust service, client library/CLI, public Homebrew/Scoop channels, agent skill and explanation page have completed their launch checks. Actual public token receipts, retained credit, recovery and browser acceptance are recorded in [pilot acceptance](acceptance.md).

## Previous patch: 0.1.5

[Release 0.1.5](https://github.com/eqty-dao/faucet/releases/tag/v0.1.5) and all four crates identify clean source `cc5da7d612e8877621d9ab76d01efefb73cdb6a7`. Its [release workflow](https://github.com/eqty-dao/faucet/actions/runs/46771701043) passed every native, offline Ubuntu build and native package-manager rehearsal before publication. The committed formula and Scoop manifest are exact verified copies of the attested release files. The paired service is deployed, and live amount-target/session recovery plus mobile/desktop acceptance are recorded in [pilot acceptance](acceptance.md). Launchpad remains deferred and no 0.1.5 PPA upload was made.

## Current patch: 0.1.6

[Release 0.1.6](https://github.com/eqty-dao/faucet/releases/tag/v0.1.6) identifies clean source `f5789ef1bedb287406518f7e692b74d548f44dfe`. The CLI automatically selects JSON for agent environments and redirected output, and readable balances/progress for human terminals. `--json` and `--human` override selection. Protocol events and accounting are unchanged.

[Exact source CI](https://github.com/eqty-dao/faucet/actions/runs/46837179831), the [native release](https://github.com/eqty-dao/faucet/actions/runs/46837310576), and the [paired service deployment](https://github.com/eqty-dao/faucet/actions/runs/46837310567) passed. All ten immutable release assets were verified against checksums, hosted-workflow provenance and the source tag. The source archive SHA256 is `cc5a4af74b022ff95bcee12d348fd777fb14966e09a58f8e9b83ef065885f349`, byte-identical in the public release and deployed service. The committed Homebrew and Scoop definitions are exact attested release copies.

Crates.io publication of the four 0.1.6 Rust crates is pending explicit operator approval. The previous registry release remains 0.1.5. Launchpad/PPA remains deferred; no 0.1.6 upload or PPA upgrade is claimed.
