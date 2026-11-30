# Local EVM fixture

These contracts run only in isolated Anvil processes, chain ID 84532 to exercise the production chain guard. They are not the public EQTY deployment. Tests set their code at fixture addresses and fund an explicitly public deterministic test key (integer 1), never an operator key.

The proxy forwards actual EVM execution, receipts and logs. It adds `l1Fee: 0` because Anvil charges no L1 fee, controls the `finalized` tag, and injects dropped requests, lost responses and hidden receipts. No production code has test bypasses.

Runtime artifacts are checked in so normal Rust builds do not download Solidity. Rebuild using Foundry 1.7.1 and Solidity 0.8.30:

```sh
forge build --root crates/service/tests/evm
python3 scripts/check-evm-fixtures.py
```

The checker compares the deployed runtime with the checked-in artifact and its source checksum. A deliberate fixture update must regenerate both artifacts and explain the change.
