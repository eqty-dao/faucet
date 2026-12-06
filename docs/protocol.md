# Faucet protocol v1

The wire contract is [OpenAPI](openapi.json). Rust types live in `eqty-faucet-protocol`. This contract supports the client-first implementation; it does not imply the public service is live.

## Encoding and work

Amounts are unsigned u128 base units encoded as canonical decimal JSON strings. Nonces, difficulty and hash outputs are canonical u64 decimal strings. No signs, whitespace, exponent notation or leading zeros. Human token amounts are converted with checked integer arithmetic. Addresses normalize to lowercase, exactly 20 bytes; hashes are 32 bytes. UUIDs identify sessions, challenges and payouts.

The canonical challenge bytes concatenate:

1. ASCII `eqty-faucet/pow/v1`, NUL, ASCII `hashwx-v1`, NUL.
2. Protocol and policy versions, each u32 big endian.
3. Session UUID and challenge UUID, each 16 bytes in UUID network order.
4. Random seed, 32 bytes.
5. Chain ID, u64 big endian.
6. Token and recipient, each 20 bytes.
7. Reward, u128 big endian.
8. Difficulty, u64 big endian.
9. Nonces per seed (463) and maximum accepted proofs, each u32 big endian.
10. Issued-at and expires-at, each Unix seconds as u64 big endian.

Let `C = SHA256(canonical_bytes)`. For candidate nonce `N`, construct the HashWX seed as `SHA256(C || big_endian_u64(N / 463))`. HashWX consumes the complete 64-bit nonce. It must produce a value strictly below `floor(2^64 / difficulty)`. Difficulty is in `[2, 2^48]`; changing it is only valid in a new challenge. This follows the upstream native puzzle's 463-attempt seed rotation; no browser-specific parameters are used.

The server adds an HMAC authentication value over the canonical challenge, outside the PoW preimage. A client returns the unchanged envelope with each proof. HMAC authentication, session binding, time bounds, remaining proof capacity, replay uniqueness and treasury/issuance reservations are server obligations; the PoW library alone does not implement these.

Independent conformance vectors are published in [pow-v1.json](../crates/protocol/vectors/pow-v1.json). The generator builds the pinned upstream C interpreter and constructs the canonical bytes separately in Python. Rust tests check the canonical encoding, native/interpreted outputs, seed rotation, maximum nonce and every bound challenge field. Reproduce with `python3 scripts/generate-pow-vectors.py` (requires a C11 compiler).

## Retry and payout semantics

Session credentials are opaque bearer secrets. Never send one across an origin change or HTTP redirect. Session recipient/asset binding is immutable. If session creation fails before the credential is received, no work has been accepted yet; creating a new session is safe. Once work starts, persist the credential and unresolved submissions before sending.

An exact retry of an accepted proof returns its original credited amount and `duplicate: true`, without adding credit again. Balance is the current server balance. A new invalid proof never earns credit. Clients account for a pending accepted proof exactly once, even if its successful response was lost.

Payout creation requires a persisted UUID `Idempotency-Key` header and amount. Repeating the same request returns the same job; reusing a key for a different amount is an `idempotency_conflict`. `queued`, `prepared`, `broadcast` and `reconciling` are not successful receipt of tokens. Only `confirmed` settles credit after the required on-chain checks. `failed` may release reserved credit only after definitive failure. Response loss and RPC timeouts must preserve reservation until reconciliation.

Temporary capacity/treasury pauses and overload errors include a retry hint. They do not authorize infinite client retries, longer CPU limits, or changing recipients/assets. A server-side challenge reservation covers the maximum proof count until expiry, so independent clients cannot oversubscribe its quoted reward.

## Native protocol v2

`/api/v1` remains ERC20 EQTY only, with unchanged canonical bytes and JSON. Native Base Sepolia ETH is served separately at `/api/v2`, with the same routes and authentication semantics, `protocol_version: 2` and `token: null`. A non-null token requires v1, and a null token requires v2. Native challenges begin with the exact bytes `eqty-faucet/pow/v2\0native\0hashwx-v1\0`, then the same ordered fixed-width fields as v1 except that no token address bytes are written. Version, chain, recipient, reward and session remain bound. Native and ERC20 proofs are not interchangeable. See [native OpenAPI](openapi-native.json).

Native payouts sign an EIP1559 call with the recipient as `to`, the payout in `value`, and empty input. Reconciliation checks the canonical finalized receipt and transaction hash, sender, recipient, nonce, value and input. Native transfers require no ERC20 event. Failed receipts restore principal credit exactly once and account for actual execution, L1 and operator fees.

## Joint protocol v3

The [joint OpenAPI](openapi-joint.json) describes `/api/v3`. A joint session uses the same ID, recipient and bearer credential for two durable asset ledgers. Session creation and proof responses report native ETH; `/api/v3/assets` advertises ETH and EQTY. The EQTY balance and payout routes use `/api/v1/sessions/{session_id}` with that same credential. A client creates no second session and performs no second PoW.

A v3 challenge retains the EQTY token, policy version and reward fields, adding required `native_reward` with the ETH asset ID, policy version and reward. Its canonical domain is `eqty-faucet/pow/v3\0joint\0hashwx-v1\0`. Append the same fields as v1 in the same order, followed by native asset ID length (u16 big endian), ASCII ID bytes, native policy version (u32 big endian) and native reward (u128 big endian). Both reward tuples are HMAC-bound and PoW-bound. V1/v2 canonical bytes remain unchanged when this field is absent.

One verified proof commits both credits and both reservations atomically in PostgreSQL. Failure of either side rolls back both; duplicate retries credit neither again. Both policies must have matching chain/network, difficulty, quote size and lifetime. Shared availability requires both budgets and treasuries. Payouts retain separate signers, nonces, gas budgets and receipt rules. No accepted proof is converted into two independent HTTP submissions.

After joint cutover, v1/v2 status and payout recovery remain available for old sessions. New sessions, challenges and proof submissions on those legacy routes return `unsupported_version`. Existing legacy credit and uncertain payout intents remain intact.
