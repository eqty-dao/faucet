# Persistent service

For the joint ETH + EQTY revision, use the [joint runtime and migration guide](joint-deployment.md). It documents schema import, existing-session recovery and cutover/rollback gates. The single-asset instructions below describe the legacy deployment.


The Rust service implements the v1 asset, status, session, challenge, proof, balance and recoverable ERC-20 payout API using PostgreSQL. It starts with issuance paused and no verified inventory. The RPC worker verifies backing and reconciles persisted transactions. [Payout operations](payouts.md) describes signer setup, funding, limits and recovery. Public deployment and a recorded transfer of the intended Base Sepolia EQTY remain launch gates. Local EVM tests do not satisfy that live gate.

## Configuration and startup

Build with `cargo build --locked -p eqty-faucet-service`. Set:

| Variable | Meaning |
| --- | --- |
| `FAUCET_DATABASE_URL` | Dedicated PostgreSQL database connection string. Use a Unix socket or private database network; the current connector uses `NoTls`. Never use an untrusted/public plaintext connection. |
| `FAUCET_POLICY_FILE` | JSON policy file, including explicit integer work/reward, budget, lifetime and admission settings. |
| `FAUCET_CHALLENGE_KEY` | Operator-generated secret, 32 random bytes encoded as 64 hexadecimal characters. Preserve it with the database backup. Do not commit it, pass it in an argument, or reuse another application's secret. |
| `FAUCET_LISTEN` | Backend socket, default `127.0.0.1:8080`. Put public traffic behind a TLS proxy with header/body/idle timeouts and connection limits. |

Run `cargo run --locked -p eqty-faucet-service`. Startup runs the native verifier's known-answer self-check, checks database connectivity and runs a checksum-verified, transactionally serialized migration. It refuses a database containing unrelated public tables when no faucet schema exists. Use a separate database and role, never the Hub database. Database credentials and invalid configuration values are not printed in errors.

[policy.fixture.json](../crates/service/examples/policy.fixture.json) illustrates the JSON shape with a fictitious token and cheap test parameters. It is exclusively a test fixture, not a deployment policy. No production reward or token deployment is selected by that example. Deployment requires the verified Base Sepolia EQTY contract, on-chain decimals/symbol and benchmark-based policy. All amounts are integer base units, encoded as canonical strings. A complete challenge's maximum reward must fit every configured issuance/liability ceiling.

The API is under `/api/v1`. `health/live` checks the process; `health/ready` checks database readiness. A ready process may truthfully advertise paused issuance. Sessions and credited balances remain readable during a treasury pause. There is no public administration, inventory-update or unpause endpoint.

## Accounting and concurrency

Every accounting mutation acquires the single configured asset's PostgreSQL `FOR UPDATE` lock before changing balances or reservations. CPU verification runs outside the transaction, with all cheap authentication, HMAC, replay, bounds and inventory checks first. After verification, the service locks and rechecks the authoritative state before committing. Separate service processes share that lock, constraints and budgets. Payout accounting uses the same asset lock before locking a session or payout.

PostgreSQL stores amounts as checked `numeric(39,0)`, limited to the unsigned 128-bit range. Session credentials have 256 bits of randomness; only a domain-separated SHA-256 digest is stored. Sessions permanently bind the asset and recipient. The database stores the immutable authenticated challenge envelope, including its original policy and reward.

Before returning a challenge, the service reserves its entire `reward * max_proofs` against inventory, outstanding liabilities and all UTC hour/day windows it can overlap. An accepted proof converts that reservation into liability and actual issuance in its acceptance window. Reservations in other overlapping windows decrease by the same amount. This prevents a challenge crossing midnight/hour boundaries from evading the actual issuance ceilings.

The unique `(challenge_id, nonce)` proof key, proof row, credit ledger entry, session balance and budget/liability mutations commit together. An exact accepted retry returns its original reward and current balance, even after expiry or a treasury pause. A changed envelope/hash or another session cannot claim that result. A failure halfway through the transaction leaves none of its changes committed.

Expiry releases only unearned reservations. Maintenance processes up to 512 expired challenges every five seconds; status/admission also reap a bounded batch. Credits, proof history and accepted ledger entries do not expire. A maintenance backlog may conservatively reduce advertised capacity until reaped; it cannot increase issuance. Budget records and ledger rows are retained for audit. Hour/day admission counters older than one day can be removed without altering credit.

Policy updates require a higher `policy_version`. Chain, contract, network, decimals and the asset ID cannot change in place. The challenge authentication key must match the stored fingerprint on restart; changing it requires an explicit future migration/key-rotation procedure. Old processes stop admitting work after a policy change. Previously issued challenges retain their original reward and difficulty. An operator pause stops new challenges; already reserved proofs remain eligible while fresh verified inventory backs them.

## Inventory boundary and limits

The RPC adapter pins balance observations to a finalized block number and hash, checks the chain, code hash, symbol, decimals and latest-head freshness, then publishes them under the accounting lock. A previously observed finalized hash must remain canonical. Older observations cannot replace newer inventory, and payout liability is reduced only after inventory has observed at least the settlement block. Native balances back outstanding per-job fee reservations plus a configured operating floor. Failed observations stop new issuance without erasing credit. The older `update_inventory` boundary exists for controlled accounting fixtures and refuses updates once RPC payouts are configured. No HTTP client can update inventory or unpause issuance.

Runtime bounds are 256 accepted connections, 128 in-flight HTTP requests, 8 KiB bodies, 15-second request deadlines, four simultaneous native verifications and 16 database connections. Verifier admission has no unbounded waiting queue. The blocking verifier retains its permit even if its HTTP request is cancelled. Database statements/locks/pool waits have finite deadlines. Transient contention returns structured overload with a retry hint.

Supplementary source heuristics allow 1200 requests per minute per actual TCP peer, with at most 4096 cached peers. Forwarded IP headers are ignored. A reverse proxy therefore shares this heuristic across clients; tune deployment admission at the trusted proxy as required. Global database issuance, liability, session admission and treasury limits remain the primary constraints, independent of wallet/IP identity. No credential or signer material appears in public status/errors. Session creation is the one intended response containing the newly created credential; all ordinary responses use `Cache-Control: no-store`.

## Verification

Run regular workspace tests and the separate PostgreSQL suite. The suite requires a dedicated database literally named `faucet_test`, creates isolated temporary databases and drops only those generated test databases. Do not point it at an application database. Set `FAUCET_TEST_DATABASE_URL` using your local test container's private connection details, then run:

```sh
cargo test -p eqty-faucet-service --test persistence --locked -- --ignored
```

The `service-postgres` CI job runs this suite against a digest-pinned PostgreSQL 16 container. It tests concurrent independent service instances, ledger rollback injection, reservation expiry, hour/day bounds, tampering, credentials, treasury pauses, immutable policy and the existing client against an actual service executable. That executable is killed and restarted with the same database/key/endpoint; the client resumes private state and keeps earned credit. Slow incomplete HTTP requests verify overload/backoff and independent liveness. These are controlled treasury fixtures, not live ERC-20 transfers.

References: [PostgreSQL row locks](https://www.postgresql.org/docs/16/explicit-locking.html#LOCKING-ROWS), [deadpool-postgres configuration](https://docs.rs/deadpool-postgres/0.14.2/deadpool_postgres/struct.ManagerConfig.html).

The payout suite additionally runs real EVM transfers on isolated Anvil processes, with a controlled proxy injecting lost broadcast responses, dropped transactions, hidden receipts and finalized-tag delays. It checks same-nonce fee replacements, pre-finality reorg recovery, exact receipt events, definitive reverts, concurrent workers, restart, durable raw-before-send ordering, bounded attempts and daily reservations. A schema-v1 fixture verifies migration without losing authenticated credit. These are local-chain tests, not evidence of funding or live Base Sepolia transfers. CI uses Foundry 1.7.1 and rebuilds the checked-in Solidity 0.8.30 fixture bytecode.

To exercise a real service-version upgrade locally, set `FAUCET_TEST_PREVIOUS_SERVICE` to the previously tested F2 executable and run the actual-client persistence test. It starts that old executable on schema v1, earns credit through the existing client, kills it, and restarts the current executable on the same endpoint/database/key. Without that optional setting, CI exercises current-process restart and the independent exact-v1-schema upgrade test.

## Explanation page and agent discovery

The service embeds the buildless page and assets at `/`, its canonical agent skill at `/skill.md`, and the OpenAPI contract at `/openapi.json`. No separate JavaScript build, site host or client-side wallet library is needed. The page performs read-only status/policy requests on the same origin; it runs no PoW and sends no credentials. Identity mismatches, malformed policies and failed refreshes clear the displayed policy rather than retaining a stale available indication. All token amounts are formatted with integer arithmetic. Static resources use `no-cache`, `nosniff` and a restrictive Content Security Policy.

The page's Ubuntu section links the release guide and requires a verified package for the selected Ubuntu series. Homebrew/Scoop examples use the public monorepo metadata. The CLI continues to embed `https://faucet.eqty.me/api/v1`; local fixture operation is not public deployment. See [page development and verification](site.md).

Deployment artifacts and observability are described in [service deployment](deployment.md). The separate private metrics listener defaults to loopback port 9090. The main API exposes build identity at `/api/v1/build`; it does not expose `/metrics`. Production containers handle SIGTERM as well as Ctrl-C.
