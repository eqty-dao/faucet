# Joint mining deployment and ledger migration

This revision is local and awaits page review before pushing. Deploy it only after preparing a verified import. Do not start it against either legacy database: joint startup refuses a `public.faucet_assets` ledger rather than hiding it behind empty schemas.

## Runtime

Use one service with `deploy/compose.yaml` plus `deploy/compose-joint.yaml`, backed by one PostgreSQL database. The schemas `eqty` and `eth` retain their existing migrations, sessions, challenges, balances, payout jobs, raw signed transactions and nonce state. Public coordination tables and triggers make session creation, capacity reservation and proof credit atomic. Each payout worker uses its schema and original dedicated signer.

Keep the original EQTY policy/challenge key and signer settings. In the private runtime environment add `FAUCET_JOINT_NATIVE_CHALLENGE_KEY` with the existing ETH challenge key. The override mounts `native-policy.json`, `native-payout-policy.json` and `secrets/native-signer.key`. The RPC must support Base Sepolia. Issuance remains paused until both workers have refreshed finalized inventory and the migration checks pass. EQTY metrics remain `/metrics`; native metrics are `/eth/metrics` on the private metrics listener.

## Import into an isolated database

1. Pause issuance and payouts on both legacy services. Stop both application containers, leaving databases running. Confirm no worker can broadcast. Record immutable image digests, config checksums and the two signer addresses.
2. Take private custom-format PostgreSQL dumps from both stopped ledgers, with owner/ACL restoration disabled. Keep encrypted copies and the existing encrypted signer/config backups. Never print keys or full database URLs.
3. Create a fresh isolated database and restore the EQTY dump's `public` tables, constraints and sequence data. Exclude only the dump's `SCHEMA public` and associated schema ownership/comment TOC entries if they conflict with the already-existing schema. Rename restored `public` to `eqty`, then create an empty `public` schema. Restore the ETH dump's public contents and rename that schema to `eth`; create empty `public` again. Restore through `pg_restore --exit-on-error --single-transaction --no-owner --no-acl`; stop on any error. Avoid text substitutions of SQL, which could alter signed envelopes or audit data.
4. Before starting the new service, compare row counts and stable checksums for every source/restored table, including migrations and audit records. Compare total earned/reserved/paid credit, outstanding liability, challenge and time-window reservations, payout IDs/idempotency keys, raw signed transaction hashes and per-signer next nonce. Confirm the original two signers remain distinct. Preserve old session IDs and token digests unchanged; do not make old independent sessions into joint pairs.
5. Start the new service against the imported database with both issuance/payout pauses retained. It applies only the new joint coordination migration, preserving existing asset migrations/checksums. Verify v1/v2 session and payout reads against both restored ledgers using private test credentials. Legacy writes for mining must be rejected. Reconcile all uncertain existing transactions using their original hashes/nonces before enabling workers to create new payments.
6. In staging, verify a joint proof, duplicate retry, rejection on either exhausted budget, server restart and client recovery. Run the PostgreSQL tests in `crates/service/tests/joint.rs`. Public rollout additionally requires controlled real payouts for both assets and encrypted backup/restore verification.
7. Coordinate the shared `eqty-dao/infra` proxy change: send all faucet paths, including `/api/v2`, to the joint service, then stop the old native application. Preserve old volumes and dumps. The Hub is unaffected. Verify public v1/v2 recovery routes, v3 status/assets/build and page resources before resuming new joint issuance.

## Rollback

Before any new write or broadcast on the joint database, revert the proxy and original images/databases. Once joint writes exist, keep all writers stopped and use a reverse migration that exports each asset schema back to its own database, preserving new credit and every nonce/raw transaction. Restoring stale pre-cutover dumps after new writes would lose credit and could duplicate payments; it is not a valid rollback. Keep the service paused while reconciling and rehearse that reverse export in staging before production cutover.
