# Service delivery and deployment

For the joint ETH + EQTY revision, use the [joint runtime and migration guide](joint-deployment.md). It documents schema import, existing-session recovery and cutover/rollback gates. The single-asset instructions below describe the legacy deployment.


The Linux service is delivered separately from the native client archives, from the same monorepo revision. The workspace version and immutable release tag identify each paired service/client release. Publishing a release and activating production issuance are separate launch gates. The current 0.1.5 pilot is deployed and its live acceptance is recorded in [pilot acceptance](acceptance.md); Launchpad/PPA follow-up is deferred.

## Exact source and image

`Service image` CI creates a clean corresponding-source archive using the existing release packager. It vendors all Cargo dependencies and retains their license/source inventory. `scripts/service-source.py` builds a two-file Docker context: the committed Dockerfile and that archive. The Dockerfile extracts only that archive, verifies its revision, and compiles offline with pinned Rust 1.97.1 and a digest-pinned Debian builder/runtime. Source files edited outside the archive cannot affect the executable.

The runtime image contains the exact archive, `BUILD-INFO.json`, dependency inventory/notices, application license and both HashWX license texts under `/usr/share/eqty-faucet`. Users can rebuild/relink with modified HashWX. The process uses UID/GID 10001, needs no recipient key, and supports a read-only root filesystem. No operator credentials are build inputs.

The workflow builds and tests pull requests and `main`. Publication and deployment run from the same immutable `vVERSION` tag as the native client release, after verifying that the tag matches the workspace version and its revision belongs to `main`. It tests the actual image before pushing `ghcr.io/eqty-dao/faucet-service:sha-REVISION` and attesting the digest. Subsequent package-channel metadata commits do not replace the paired service image with another source revision. Configure the faucet's `production` environment to permit release tags `v*`; the independent infra repository retains its main-only environment. Deploy by immutable digest, verify the GitHub provenance and OCI revision, and compare `/api/v1/build` with the client release revision. The source archive is also retained as a CI artifact. Public readability of the published registry package must be verified before an unauthenticated production pull is claimed.

Reproduce from a clean committed checkout:

```sh
python3 scripts/service-source.py --output /tmp/eqty-service-source
```

Read `service-source.json` for the exact context, revision, version and archive checksum. Build that context for `linux/amd64`, passing its revision as `SOURCE_REVISION`. The initial production target is Linux amd64. Native client builds still cover the separately documented platform matrix.

`smoke-service-image.py` renders and starts the actual production Compose definition, retaining healthchecks, CPU/memory limits, private database networking, read-only root, capabilities and tmpfs options. Explicit fixture overrides isolate project/network/volume names, expose only a loopback test API and mount controlled configuration through Docker volumes. RPC and signer configuration are absent. It checks image readiness/source identity, a private metrics listener, authenticated persisted fixture credit, graceful SIGTERM and `pg_dump`/restore into a different database. It stops the original process before starting the restored process. Its temporary project resources are uniquely named and removed. This is a controlled accounting fixture, not a live payment. Database health probes TCP, so the entrypoint's temporary Unix-only initialization server cannot report readiness prematurely.

## Host and configuration

`deploy/compose.yaml` owns only the faucet application and its dedicated PostgreSQL volume on the existing Hub VPS. The shared HTTPS edge and both host routes belong to [eqty-dao/infra](https://github.com/eqty-dao/infra), with its own CI and Compose project. This application's CI never copies, restarts or reloads Caddy or the Hub.

The HTTP application joins the pre-existing external `eqty-proxy` network as `eqty-faucet`; the database has no published port and an internal network. Only Caddy publishes ports 80/443. Compose bounds service/database CPU at 0.5/0.35 with 384 MiB memory each. The selected shared VPS has 2 CPUs and 8 GiB; verify actual load before increasing admission. The service's 9090 telemetry port is internal and never forwarded by the proxy.

Supply operator-owned files beside the Compose file:

- `policy.json`: explicit approved work/reward/admission policy; no fixture values in production. This public configuration must be readable by container UID 10001, for example mode 0644 inside the private deployment directory.
- `payout-policy.json`: verified chain/token/runtime/signer and explicit gas/payout policy, also readable by container UID 10001.
- `runtime.env`, mode 0600: dedicated `FAUCET_DATABASE_URL`, challenge key and HTTPS `FAUCET_RPC_URL`. Preserve the challenge key with database backups.
- `secrets/postgres-password`, mode 0600: the dedicated database password matching the URL. Use no other application's database credentials.
- `secrets/signer.key`, mode 0600 and owned by UID/GID 10001: dedicated funded Base Sepolia signer. The loader rejects symlinks, hard links and permissive modes.

Set `FAUCET_IMAGE` to the verified digest in the Compose interpolation environment. The shared Caddy repository owns the fixed `faucet.eqty.me` route. Credentials must remain outside source control, build contexts, command arguments and logs. Back up encrypted signer/challenge/database secrets to the operator's verified backup key before launch. The operator funds ordinary test EQTY plus native gas; minting or another token is not a funding substitute.

Startup applies checksum-verified migrations and starts with issuance paused. Configure DNS to the chosen host and verify TLS, root page, `/skill.md`, `/openapi.json`, live/ready health, build identity and actual advertised policy. Only after the recorded live payment, approved calibrated economics, backing and recovery checks pass should the operator invoke `resume-issuance`. Use the same image and environment for operator commands. See [payout operations](payouts.md).

For the first shared-proxy migration, provision the application database, operator files, external network and deployment credentials first. The application deployment starts and checks its private backend before its mandatory public HTTPS probe. That probe retries for at most ten minutes, allowing the operator to perform the reviewed Caddy certificate/port handoff after both private backends are healthy. A failed public probe fails deployment; it never substitutes HTTP or skips TLS verification. Proxy migration rollback restores the old Hub proxy while preserving both applications and databases.

## Monitoring and logs

`/api/v1/build` exposes package/protocol version and embedded source revision. Local builds without an explicit build revision say `unreleased`. The service also supports `--version` without database configuration.

A separate listener, `FAUCET_METRICS_LISTEN`, defaults to `127.0.0.1:9090`; the container uses 0.0.0.0:9090 on its private network. `/metrics` serves Prometheus aggregate telemetry: current liabilities/reservations, finalized token/native inventory and age, issuance/payout pauses, critical fault, pending payout states, current issuance and native/payout budgets, process verification count and active verifiers. No session IDs, credentials, recipient list, RPC URLs or private keys appear there. Counters reset on process restart; PostgreSQL ledgers/budgets remain authoritative. Prometheus numeric samples may lose integer precision, so use the ledger/API's canonical strings for accounting.

Alert on critical faults, persistent RPC/inventory staleness, unavailable database, low native/token backing, exhausted budgets, a growing reconciliation queue, verifier saturation, disk space and backup failures. Logs include structured newly credited work, generic SQLSTATE failures and bounded worker error messages; they never echo bearer headers, raw request bodies, remote RPC error text or keys. Docker rotates logs at 10 MiB with three files per container.

SIGTERM and Ctrl-C drain the public server and stop the worker. Compose gives 30 seconds; uncertain transactions remain persisted and recover at the same nonce. A liveness response does not imply available treasury, and a pending hash does not imply a settled payout.

## Backup, restore and rollback

Take an operator-coordinated backup: pause issuance and new payout broadcasts, stop the service with SIGTERM, and dump the dedicated PostgreSQL database using the image's matching PostgreSQL 16 tools. Preserve the exact service digest, policies, signer, challenge key and database password as one encrypted recovery set. Keep the encryption recipient fingerprint verified and a copy outside the VPS. Do not store plaintext backup secrets in Git or a public CI artifact. The planned recovery boundary is the backup snapshot; accepted activity after a backup requires newer backups/WAL recovery or explicit audit reconciliation.

Restore into a new empty dedicated database while all instances using this signer are stopped. Verify checksums, keys, immutable asset identity, balances, proof ledger, payout jobs, raw transaction/nonce history and budget reservations before resuming. Run exactly one active deployment against the restored accounting state. An earlier backup may not know transactions sent after its snapshot; unexpected nonce consumption must pause for investigation, not reset the nonce or release uncertain jobs. The image smoke test verifies authenticated credit through actual backup/restoration; final deployment acceptance additionally checks its real persisted state and payout recovery.

For rollback, pause new work/broadcasts and retain the current database/keys. Use the previous verified image only if its migration support includes every applied schema version; an older binary correctly refuses an unknown migration. Never change applied migration checksums or erase history to make rollback start. If schema rollback is incompatible, keep issuance paused and deploy a reviewed forward fix. Restore an older backup only through the coordinated reconciliation procedure above.

## Independent native ETH deployment

The same paired service/client release also supports `/api/v2` through a second Compose project, `eqty-faucet-eth`, using `deploy/compose-native.yaml`. Provision `~/eqty-faucet-eth` with its own runtime.env, challenge key, PostgreSQL password, policy.json, payout-policy.json and signer.key. Never reuse the EQTY signer or database: nonce allocation and credit accounting are isolated per deployment. Native policy has `token: null`, symbol ETH and 18 decimals; payout policy also has `token: null` and an all-zero `code_hash` because there is no token contract. Use a distinct random signer with an encrypted recovery backup. Both deployments must have different signer addresses.

Run `scripts/deploy-service.py --asset eth --release RELEASE --image IMMUTABLE_DIGEST`. Tagged-release CI upgrades both provisioned deployments with the same tested image; it does not replace operator configuration. The native project has a separate lock, volumes and Docker network alias `eqty-faucet-eth`. It binds no host ports, caps service CPU at 0.5 and memory at 256 MB, and caps its database CPU at 0.25 and memory at 256 MB. The existing private infra repository owns the additional `/api/v2/*` proxy route. Hub containers and credentials are unchanged.

Use the native project's Compose definition and configuration for its operator pause/resume commands, private metrics, pg_dump/restore and restart checks. Keep challenge key, signer and database backup together under encryption. `smoke-service-image.py --asset eth` tests the real native Compose definition and authenticated credit restoration without any public funds. Public activation additionally requires approved economics, fresh finalized backing and an owned-recipient native payout. FundingVault approval and bridging are external treasury steps; neither is implied by a successful deployment.
