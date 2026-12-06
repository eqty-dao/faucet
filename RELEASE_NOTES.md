# EQTY Faucet 0.3.0

Every mining proof now earns Base Sepolia ETH and test EQTY together. Start with `eqty-faucet mine --address 0xYOUR_ADDRESS`; Base Sepolia and one CPU thread are defaults. A normal run stops after earning enough new credit for both minimum payouts. Use `--until 0.02 ETH` or `--until 20 EQTY` to choose another goal, or explicit `--continuous` for ongoing mining.

The Rust library exposes `JointClient`, and the CLI reports both balances and payout progress. The page and agent skill describe one mining action with both rewards. Existing single-asset sessions retain status and payout recovery through `--asset eqty` or `--asset eth`.

Protocol v3 binds both rewards to one proof and commits both credits and reservations atomically. Separate payout signers and nonce state are preserved. Operators must complete the documented database migration before enabling joint deployment.
