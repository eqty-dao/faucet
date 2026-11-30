ALTER TABLE faucet_assets ADD COLUMN payout_policy jsonb;
ALTER TABLE faucet_assets ADD COLUMN payout_fault text;
ALTER TABLE faucet_assets ADD COLUMN payouts_paused boolean NOT NULL DEFAULT false;
ALTER TABLE faucet_assets ADD COLUMN inventory_block bigint NOT NULL DEFAULT 0 CHECK (inventory_block >= 0);
ALTER TABLE faucet_assets ADD COLUMN inventory_block_hash bytea CHECK (inventory_block_hash IS NULL OR octet_length(inventory_block_hash)=32);
ALTER TABLE faucet_assets ADD COLUMN native_balance faucet_amount NOT NULL DEFAULT 0;
ALTER TABLE faucet_assets ADD COLUMN native_reserved faucet_amount NOT NULL DEFAULT 0;

CREATE TABLE faucet_signers (
    asset_id text PRIMARY KEY REFERENCES faucet_assets(id),
    chain_id bigint NOT NULL CHECK (chain_id=84532),
    sender bytea NOT NULL CHECK (octet_length(sender)=20),
    next_nonce numeric(20,0) CHECK (next_nonce >= 0 AND next_nonce <= 18446744073709551615)
);
CREATE TABLE faucet_payout_budgets (
    asset_id text NOT NULL REFERENCES faucet_assets(id),
    start_at bigint NOT NULL,
    token_allocated faucet_amount NOT NULL DEFAULT 0,
    native_reserved faucet_amount NOT NULL DEFAULT 0,
    native_spent faucet_amount NOT NULL DEFAULT 0,
    PRIMARY KEY (asset_id,start_at)
);
CREATE TABLE faucet_payouts (
    id uuid PRIMARY KEY,
    session_id uuid NOT NULL REFERENCES faucet_sessions(id),
    idempotency_key uuid NOT NULL,
    amount faucet_amount NOT NULL CHECK (amount>0),
    policy jsonb NOT NULL,
    recipient bytea NOT NULL CHECK (octet_length(recipient)=20),
    state text NOT NULL CHECK (state IN ('queued','prepared','broadcast','reconciling','confirmed','failed')),
    native_reserved faucet_amount NOT NULL,
    budget_day bigint NOT NULL,
    required_confirmations bigint NOT NULL CHECK (required_confirmations>0),
    confirmations bigint NOT NULL DEFAULT 0 CHECK (confirmations>=0),
    error text,
    created_at bigint NOT NULL,
    last_polled_at timestamptz NOT NULL DEFAULT '-infinity',
    UNIQUE (session_id,idempotency_key)
);
CREATE UNIQUE INDEX faucet_one_pending_payout ON faucet_payouts(session_id)
    WHERE state IN ('queued','prepared','broadcast','reconciling');
CREATE INDEX faucet_payout_poll ON faucet_payouts(last_polled_at,id)
    WHERE state IN ('queued','prepared','broadcast','reconciling');
CREATE TABLE faucet_nonce_allocations (
    asset_id text NOT NULL REFERENCES faucet_signers(asset_id),
    nonce numeric(20,0) NOT NULL CHECK (nonce>=0 AND nonce<=18446744073709551615),
    payout_id uuid NOT NULL UNIQUE REFERENCES faucet_payouts(id),
    PRIMARY KEY (asset_id,nonce)
);
CREATE TABLE faucet_transactions (
    id uuid PRIMARY KEY,
    payout_id uuid NOT NULL REFERENCES faucet_payouts(id),
    sequence integer NOT NULL CHECK (sequence BETWEEN 0 AND 8),
    hash bytea NOT NULL UNIQUE CHECK (octet_length(hash)=32),
    raw bytea NOT NULL CHECK (octet_length(raw) BETWEEN 1 AND 8192),
    fee faucet_amount NOT NULL,
    priority faucet_amount NOT NULL,
    broadcast_count integer NOT NULL DEFAULT 0 CHECK (broadcast_count>=0),
    last_broadcast_at bigint NOT NULL DEFAULT 0,
    created_at bigint NOT NULL,
    UNIQUE (payout_id,sequence)
);
CREATE TABLE faucet_payout_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    payout_id uuid NOT NULL REFERENCES faucet_payouts(id),
    state text NOT NULL,
    transaction_hash bytea CHECK (transaction_hash IS NULL OR octet_length(transaction_hash)=32),
    block_number bigint,
    block_hash bytea CHECK (block_hash IS NULL OR octet_length(block_hash)=32),
    reason text,
    created_at bigint NOT NULL
);
CREATE TABLE faucet_settlements (
    payout_id uuid PRIMARY KEY REFERENCES faucet_payouts(id),
    transaction_hash bytea NOT NULL CHECK (octet_length(transaction_hash)=32),
    block_number bigint NOT NULL CHECK (block_number>=0),
    block_hash bytea NOT NULL CHECK (octet_length(block_hash)=32),
    succeeded boolean NOT NULL,
    amount faucet_amount NOT NULL,
    native_spent faucet_amount NOT NULL,
    settled_at bigint NOT NULL
);
