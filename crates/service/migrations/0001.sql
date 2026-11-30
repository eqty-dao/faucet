CREATE DOMAIN faucet_amount AS numeric(39,0)
    CHECK (VALUE >= 0 AND VALUE <= 340282366920938463463374607431768211455);

CREATE TABLE faucet_assets (
    id text PRIMARY KEY,
    policy jsonb NOT NULL,
    key_digest bytea NOT NULL CHECK (octet_length(key_digest) = 32),
    liability faucet_amount NOT NULL DEFAULT 0,
    challenge_reserved faucet_amount NOT NULL DEFAULT 0,
    inventory faucet_amount NOT NULL DEFAULT 0,
    inventory_at bigint NOT NULL DEFAULT 0,
    inventory_healthy boolean NOT NULL DEFAULT false,
    paused boolean NOT NULL DEFAULT true
);
CREATE TABLE faucet_sessions (
    id uuid PRIMARY KEY,
    asset_id text NOT NULL REFERENCES faucet_assets(id),
    recipient bytea NOT NULL CHECK (octet_length(recipient) = 20),
    token_digest bytea NOT NULL UNIQUE CHECK (octet_length(token_digest) = 32),
    earned faucet_amount NOT NULL DEFAULT 0,
    reserved faucet_amount NOT NULL DEFAULT 0,
    paid faucet_amount NOT NULL DEFAULT 0,
    created_at bigint NOT NULL,
    CHECK (reserved + paid <= earned)
);
CREATE TABLE faucet_challenges (
    id uuid PRIMARY KEY,
    session_id uuid NOT NULL REFERENCES faucet_sessions(id),
    envelope jsonb NOT NULL,
    reward faucet_amount NOT NULL,
    remaining integer NOT NULL CHECK (remaining BETWEEN 0 AND 4096),
    expires_at bigint NOT NULL,
    released boolean NOT NULL DEFAULT false
);
CREATE INDEX faucet_challenge_expiry ON faucet_challenges(expires_at) WHERE NOT released;
CREATE INDEX faucet_challenge_session ON faucet_challenges(session_id) WHERE NOT released;
CREATE TABLE faucet_budgets (
    asset_id text NOT NULL REFERENCES faucet_assets(id),
    period bigint NOT NULL CHECK (period IN (3600, 86400)),
    start_at bigint NOT NULL,
    issued faucet_amount NOT NULL DEFAULT 0,
    reserved faucet_amount NOT NULL DEFAULT 0,
    PRIMARY KEY (asset_id, period, start_at)
);
CREATE TABLE faucet_challenge_budgets (
    challenge_id uuid NOT NULL REFERENCES faucet_challenges(id),
    asset_id text NOT NULL,
    period bigint NOT NULL,
    start_at bigint NOT NULL,
    PRIMARY KEY (challenge_id, period, start_at),
    FOREIGN KEY (asset_id, period, start_at) REFERENCES faucet_budgets(asset_id, period, start_at)
);
CREATE TABLE faucet_proofs (
    challenge_id uuid NOT NULL REFERENCES faucet_challenges(id),
    nonce numeric(20,0) NOT NULL CHECK (nonce >= 0 AND nonce <= 18446744073709551615),
    hash numeric(20,0) NOT NULL CHECK (hash >= 0 AND hash <= 18446744073709551615),
    reward faucet_amount NOT NULL,
    accepted_at bigint NOT NULL,
    PRIMARY KEY (challenge_id, nonce)
);
CREATE TABLE faucet_ledger (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id uuid NOT NULL REFERENCES faucet_sessions(id),
    challenge_id uuid NOT NULL,
    nonce numeric(20,0) NOT NULL,
    amount faucet_amount NOT NULL,
    created_at bigint NOT NULL,
    UNIQUE (challenge_id, nonce),
    FOREIGN KEY (challenge_id, nonce) REFERENCES faucet_proofs(challenge_id, nonce)
);
CREATE TABLE faucet_session_admission (
    asset_id text NOT NULL REFERENCES faucet_assets(id),
    minute bigint NOT NULL,
    count integer NOT NULL CHECK (count > 0),
    PRIMARY KEY (asset_id, minute)
);
