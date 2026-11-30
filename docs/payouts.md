# ERC-20 payout operations

The worker sends ordinary ERC-20 transfers from an operator-funded dedicated signer. It never mints tokens, substitutes another contract, uses mainnet, or requests a recipient private key. Test EQTY does not pay native gas.

## Identity and funding

The intended deployment is Base Sepolia, chain **84532**, token **0x24159513a74ca294f5367764557438d318eb7ffe**, symbol **EQTY**, decimals **18**. Read-only verification at block 65726303 found a 2407-byte runtime with keccak256 **0x9a52a63c6c7d001af783dd6a3cad1d3f288a508db3b81ef6c38d85779386660c**. This pins the observed deployment; it is not a formal source-to-bytecode verification or a live transfer acceptance result. Reverify against the intended RPC before deployment. See [the EQTY contract](https://github.com/eqty-dao/eqty-contracts) and [Base networks](https://docs.base.org/get-started/connect-to-base).

Create a wallet used only by this service on this testnet. Fund it with existing test EQTY and separate Base Sepolia ETH. Keep token inventory, native fee budget and operational floor explicit. Do not mix it with an operator's personal wallet, another service or a public recipient wallet. Another process using the signer can consume nonces and force a critical reconciliation pause.

Store the private key in an operator-owned regular file with mode `0600`, in a directory with mode `0700`. Symlinks, hard links and group/world-accessible keys are refused. The service loads the signer once and checks its public address. Keep encrypted backups offline; restore the same key with the database and challenge-authentication key. Never put key material in command arguments, a repository, a container build context, logs or an issue. The repository excludes `.secrets`, key files and encrypted key backups from its Docker context.

## Configuration

Use the variables in [service configuration](service.md), plus all three of:

| Variable | Meaning |
| --- | --- |
| `FAUCET_RPC_URL` | HTTPS Base Sepolia JSON-RPC endpoint. Literal loopback HTTP is allowed for local tests only. No redirects. |
| `FAUCET_PAYOUT_POLICY_FILE` | Explicit JSON payout policy. |
| `FAUCET_SIGNER_KEY_FILE` | Path to the private signer key file, 64 hex digits with optional `0x`. |

Supplying only part of this configuration fails startup. Restarting a database with configured payouts without these settings also fails. With none supplied on a fresh accounting fixture, payout requests return `treasury_unavailable`. The RPC client bounds response size, connect/request timeouts and disables hidden retries. Remote error text and endpoint credentials are not logged.

Payout policy fields have no production defaults:

| Field | Unit and purpose |
| --- | --- |
| `version` | Positive monotonic revision; changes are refused while any job is pending. Each job saves its policy for audit. |
| `chain_id`, `token`, `code_hash`, `signer` | Immutable testnet, runtime and dedicated wallet identity. |
| `required_confirmations` | Minimum canonical L2 block depth, additionally gated by RPC `finalized`. |
| `max_gas` | Execution gas limit, 21000 through 1000000. |
| `max_fee_per_gas`, `max_priority_fee_per_gas` | Integer wei strings; EIP-1559 execution caps. |
| `native_reserve_per_job` | Wei reserved for one payment including L1/operator fee allowance. Must exceed maximum execution cost. |
| `native_daily_allocation_limit` | Wei ceiling on the UTC day's reserved plus actually spent native fees. |
| `min_native_balance` | Additional wei operating floor. |
| `payout_daily_allocation_limit` | Token base units allocated to jobs in one UTC day; failed jobs still consume their allocation. |
| `max_pending_jobs` | Global queued/prepared/broadcast/reconciling bound, at most 1024. One pending job per session. |
| `max_broadcast_attempts` | Total admitted network submissions per job, including lost responses and replacements, at most 100. |
| `max_replacements` | Same-nonce replacements, at most 8. |
| `broadcast_interval_seconds` | Minimum spacing between network submissions. |
| `replacement_delay_seconds` | Minimum age before a fee replacement, at least the broadcast interval. |
| `poll_interval_seconds` | Worker interval, 1 through 60. Each pass considers at most 8 oldest-polled jobs. |
| `max_head_age_seconds` | Latest-block staleness limit, 1 through 600. |

All amounts use canonical unsigned decimal strings. Policy `chain_id` must equal 84532 and match the service asset. The token policy must come from the verified intended deployment. The local EVM fixture addresses, key and economic values are exclusively test data.

For funded local startup, run the worker first and inspect healthy inventory, then use the same environment with `eqty-faucet-service resume-issuance`. Use `pause-issuance` to stop new challenges. Existing fully reserved challenges can still be submitted while backing is healthy. `pause-payouts` stops new payout admission, preparation and broadcast but allows receipt reconciliation. `resume-payouts` lifts that separate pause. There are no public administration routes.

## Accounting and finality

`POST /api/v1/sessions/{id}/payouts` requires the session bearer token and a UUID `Idempotency-Key`. The immutable session recipient is used, never a request-supplied destination. Same key and amount returns the same job after restart; changing the amount conflicts. A new job reserves earned credit and its native fee allowance atomically, subject to payout min/max and daily/global limits.

The database serializes signer nonce allocation. Before any broadcast it commits the signed EIP-1559 raw bytes, hash, nonce, fee caps and prepared state. Network-attempt admission is also committed before sending. A crash, timeout, lost response or already-known response retains the reservation. Subsequent attempts use persisted bytes or a previously committed replacement with the same nonce, destination, input and value. Initial fees leave headroom for configured replacements; replacements increase both fee components and remain within caps. Reaching an attempt/cap limit leaves the job pending for operator reconciliation, not failed or repaid at a different nonce.

The worker checks every known attempt hash before signing or resubmitting. A canonical receipt stays `reconciling` until the configured depth **and** RPC `finalized` cover its block. It verifies transaction hash, sender, token destination, canonical block hash, status and exactly one expected token `Transfer(sender, recipient, amount)` event. A status-zero finalized receipt releases reserved credit once and charges actual gas. A valid successful finalized receipt marks the amount paid and decreases outstanding token liability once. Missing events, code/chain changes and unexplained nonce consumption cause a persistent critical pause. A pre-finality reorg retains credit and recovers using the original nonce and known raw transactions.

Inventory is pinned to finalized balances. Settlement cannot reduce liability until the inventory observation reaches the receipt block, preventing an old high balance from backing new rewards after tokens have left the signer. Lower/replayed block observations are rejected or ignored, never retimestamped as current. This is deliberately conservative while transfers await finality. It trusts the configured RPC's chain evidence; it does not implement independent consensus verification.

Base charges execution, L1 data and operator fees. The signed execution envelope bounds gas and per-gas price, **not the future total Base fee**. Admission checks execution at the configured maximum plus twice the sum of the current maximum of `getL1Fee` and `getL1FeeUpperBound` and the operator estimate, using the GasPriceOracle predeploy. Actual settlement records `gasUsed * effectiveGasPrice + l1Fee + getOperatorFee(gasUsed)` at the receipt block. A reserve overrun is recorded and persistently pauses further issuance/broadcasts. Network parameter changes can exceed an estimate; use dedicated bounded funding and margins. See [Base fees](https://docs.base.org/specifications/transactions/network-fees) and [Base finality](https://docs.base.org/specifications/transactions/transaction-finality).

## Recovery and reconciliation

Back up the complete PostgreSQL database, signer and challenge key together. Schema migrations are checksum-verified and serialized. Never alter an applied migration or truncate nonce, job, settlement, ledger or budget history. There is no automatic expiration of earned credit or uncertain payouts.

Inspect `faucet_payouts`, its saved `policy`, `faucet_nonce_allocations`, `faucet_transactions`, append-only `faucet_payout_events` and unique `faucet_settlements`. Public pending jobs expose known transaction hashes and truthful states, never raw signing secrets. For an RPC outage, restore connectivity and the worker reconciles the existing hashes. For a dropped transaction, it rebroadcasts the persisted candidate or creates a bounded replacement. For insufficient funds, top up the same signer with the intended assets and allow a fresh finalized snapshot. Do not mint, credit a fake inventory balance, cancel a reservation, reset the nonce or create another job as a workaround for uncertainty.

For a critical fault, stop new activity and establish the canonical outcome using independent trusted RPC/explorer evidence. A restored RPC may still settle a known valid receipt while the fault remains latched. Unknown external nonce consumption or missing expected events requires explicit operator investigation; the software intentionally has no command that force-releases an unresolved job. Keep it reserved until a reviewed reconciliation/migration establishes the outcome. After all jobs have definite recorded outcomes, set `FAUCET_ACKNOWLEDGE_FAULT` to the exact persisted reason and run `eqty-faucet-service acknowledge-payout-fault`. This refuses pending jobs, clears the fault while retaining the issuance pause, and requires a fresh healthy observation before `resume-issuance`.

## Live acceptance gate

Before publishing the faucet as usable, record an actual payment of the intended test EQTY from the funded dedicated signer to an owned test recipient. Save chain/token/decimals, amount, job ID, raw-transaction hash, nonce, canonical successful receipt, exact Transfer event, finality/depth and recipient balance before/after. The balance delta must equal the payment. Do not count local Anvil transfers, a simulated call, a signing result, a pending transaction or fixture credits as live acceptance. Keep issuance paused if this gate is unmet.
