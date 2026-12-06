# Initial production policy

Joint revision (released as 0.3.0 on 6 December 2026): every proof earns both rewards, 0.00025 ETH and 0.25 test EQTY. The default CLI run targets both payout minima, 0.01 ETH plus 10 EQTY, with one CPU thread on Base Sepolia. This is 40 proofs at the current policy. Existing hourly/daily issuance, liability and gas budgets remain per asset; both must admit a challenge before work is issued. No budget increase is implied. Explicit `--until AMOUNT ASSET` selects a stop condition only; `--continuous` alone removes preset bounds.


Status: the pilot is active. The operator approved a target of 1 to 2 EQTY per minute, a 10-EQTY payout threshold and initial global limits of 100 EQTY/hour, 1,000 EQTY/day and 0.02 ETH/day for gas. The calibration below targets the middle of the earnings range on the reference CPU. These values are explicit launch inputs, not service defaults. Backing, recovery and public acceptance checks are recorded in [pilot acceptance](acceptance.md). Any subsequent activation still requires those checks. Review limits using measured usage, gas costs and abuse signals before increasing them.

The original EQTY pilot uses Base Sepolia (84532), test EQTY at `0x24159513a74ca294f5367764557438d318eb7ffe`, 18 decimals. The funded signer is `0x2af1ab2c3ab2bf75268fc4d26786c34774beb7f6`. The verified token runtime hash is `0x9a52a63c6c7d001af783dd6a3cad1d3f288a508db3b81ef6c38d85779386660c`.

| Work and token accounting | Initial value |
| --- | --- |
| Policy version | 2 |
| HashWX difficulty | 4,400,000 |
| Reward per accepted proof | 0.25 EQTY |
| Minimum / automatic payout | 10 EQTY |
| Maximum single payout | 1,000 EQTY |
| Global issuance hour / UTC day | 100 / 1,000 EQTY |
| Maximum outstanding liability | 1,000 EQTY |
| Challenge lifetime / maximum proofs | 300 seconds / 16 |
| Maximum overlapping challenges per session | 2 |
| Session creation / retained session cap | 30 per minute / 10,000 |
| Maximum inventory observation age | 300 seconds |

Calibration uses the recorded single-worker Ubuntu x86-64 CI measurement of 436,388 attempts/second from [the baseline run](https://github.com/eqty-dao/faucet/actions/runs/46309903543/job/141493709777). Expected time is difficulty divided by attempts/second: about 10.1 CPU seconds per proof, 40.3 CPU seconds per EQTY, and 6.7 CPU minutes per minimum payout. This corresponds to about 1.49 EQTY per minute. The recorded matrix spans 225,836 to 439,876 attempts/second, corresponding to about 19.5 to 10 seconds per proof and 0.77 to 1.50 EQTY per minute. A later local Apple ARM64 observation of 528,566 attempts/second corresponds to 8.3 seconds per proof and 1.80 EQTY per minute. The 1-to-2 target is a reference calibration, not a guaranteed rate on every machine; individual searches are random and contention, thermals and newer hardware change performance.

A bounded five-minute single-worker run should earn roughly 7.4 EQTY at the reference rate, before protocol/network overhead. That is below the payout threshold; the client preserves the credit for a later bounded run. Forty proofs earn the minimum payout. A live read of the configured Anchor contract at `0xe518BB784B8cB17e6F16e445A9275A16d61700b5` on 2026-11-30 returned `quoteEqtyCost(1) = 10000000000000000000`: 10 EQTY per billable anchor, matching one minimum payout. With the proposed daily cap, the initial 10,000-EQTY treasury covers ten full-cap days before replenishment; unused capacity is not spent. Payout requests still require confirmed finality before receipt is reported. CPU usage is foreground, explicitly bounded, and controlled by the client. This policy imposes a measurable cost; it does not prove economic unprofitability or exclude optimized GPU implementations. Test EQTY has no promised monetary value, and no work is sold to fund the service.

| Native gas and payout admission | Initial value |
| --- | --- |
| Execution gas limit / fee ceiling | 100,000 gas / 1 gwei |
| Priority fee ceiling | 0.1 gwei |
| Native reserve per pending job | 0.0002 ETH |
| Minimum native operating balance | 0.005 ETH |
| Daily native allocation limit | 0.02 ETH |
| Daily token payout allocation limit | 1,000 EQTY |
| Pending jobs | 32 |
| Broadcast attempts / replacements | 8 / 2 |
| Broadcast / replacement / poll intervals | 10 / 120 / 10 seconds |
| Maximum RPC head age | 300 seconds |
| Required confirmation depth | 1, plus canonical finalized-block coverage |

Admission reserves the full native allowance for every job, in addition to the operating floor. At most 0.0064 ETH is reserved across 32 simultaneous jobs. The execution fee ceiling is at most 0.0001 ETH; the remaining allowance accommodates Base L1/operator fees. Future total chain fees cannot be strictly capped by this estimate. Actual fees are accounted for; an overrun pauses the worker for investigation. Daily allocation limits are conservative admission limits, not promises that every allocation is spent or later freed within that day. Uncertain transactions retain their intent, nonce and reservations.

The operator approved funding of 10,000 test EQTY and 0.1 Base Sepolia ETH. Funding and the separate local live acceptance are recorded in the orchestration evidence. Recheck the actual finalized inventory immediately before activation. Never replace these production values with cheap test fixture difficulty for public acceptance.

The operator raised the maximum single payout to 1,000 EQTY on 2026-12-01 (policy version 2). The minimum and automatic payout threshold remain 10 EQTY. A CLI token target can exceed the single-payout maximum and is earned across multiple automatic payouts. The target counts newly earned credit, not confirmed transfers; pending payouts and credit below the minimum remain visible in session status. Global hourly, daily and gas budgets are unchanged.

## Native ETH pilot, approved 4 December 2026

Native ETH is an independent asset on Base Sepolia, with its own signer, database and budget. Its issuance remains paused until funded backing and a real owned-recipient payout are verified. The operator approved these start values:

| Setting | Native ETH |
| --- | --- |
| Asset policy / API protocol version | 1 / 2 |
| Reward / HashWX difficulty | 0.00025 ETH / 4,400,000 |
| Minimum and automatic payout | 0.01 ETH |
| Maximum single payout | 0.05 ETH |
| Global hourly / daily issuance | 0.05 / 0.25 ETH |
| Outstanding liability cap | 0.25 ETH |
| Gas reserve per job / operating floor | 0.0002 / 0.005 ETH |
| Daily gas / principal payout allocation | 0.02 / 0.25 ETH |

The other work, confirmation and retry limits follow the EQTY pilot above. Forty proofs earn 0.01 ETH, approximately 6.7 CPU minutes at the reference rate, with random completion time. Maximum issuance is 7.5 ETH in 30 days; unused allowance is not consumed. Principal, earned credit and outstanding challenges share native backing with gas reservations and the operating floor. Payout principal is already part of earned liabilities and is not reserved twice. Gas-only daily accounting includes actual Base execution, L1 and operator fees.

[FundingVault request #149](https://github.com/ethpandaops/fundingvault/issues/149) asks for 10 Ethereum Sepolia ETH/month, to bridge to Base Sepolia. Submitted does not mean approved or funded. The verified receiving address is `0x2af1ab2c3ab2bf75268fc4d26786c34774beb7f6`, also published in the TXT record at faucet.eqty.me. Keep this grant receiving address separate from the dedicated native Base Sepolia payout signer. No mainnet funds are involved.

The operator treasury seeded the dedicated native signer `0xb32533ab041a9829b570ceeb86ec0617939f3b89` with 0.1 Base Sepolia ETH. The first 0.01-ETH owned-recipient payout was finalized with [transaction 0xacbc390b...](https://sepolia.basescan.org/tx/0xacbc390bab6b5a42f4bac59ee6de15649052448539a38c9e3c06a73235b08385), costing 630,011,191,163 wei in actual Base fees. This seed and acceptance payment are separate from the pending FundingVault request.
