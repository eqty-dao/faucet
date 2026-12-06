-- All mirror operations run inside the verified EQTY transaction, never over HTTP.
CREATE TABLE public.faucet_joint_sessions (
    id uuid PRIMARY KEY REFERENCES eqty.faucet_sessions(id),
    FOREIGN KEY (id) REFERENCES eth.faucet_sessions(id)
);

CREATE FUNCTION public.joint_native_funded(extra numeric, at_time bigint) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE a eth.faucet_assets%ROWTYPE; p jsonb; required numeric;
BEGIN
    SELECT * INTO STRICT a FROM eth.faucet_assets FOR UPDATE;
    p := a.payout_policy;
    IF p IS NULL OR a.payout_fault IS NOT NULL OR NOT a.inventory_healthy
       OR at_time < a.inventory_at OR at_time-a.inventory_at > (a.policy->>'inventory_max_age_seconds')::bigint
    THEN RAISE EXCEPTION 'joint_treasury' USING ERRCODE='P0001'; END IF;
    required := a.liability+a.challenge_reserved+extra;
    IF required > a.inventory OR required > (a.policy->>'liability_limit')::numeric
       OR required+a.native_reserved+(p->>'native_reserve_per_job')::numeric+(p->>'min_native_balance')::numeric > a.native_balance
    THEN RAISE EXCEPTION 'joint_treasury' USING ERRCODE='P0001'; END IF;
END $$;

CREATE FUNCTION public.joint_session_created() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE a eth.faucet_assets%ROWTYPE; admission_minute bigint;
BEGIN
    SELECT * INTO STRICT a FROM eth.faucet_assets FOR UPDATE;
    IF (SELECT count(*) FROM eth.faucet_sessions) >= (a.policy->>'max_sessions')::integer
    THEN RAISE EXCEPTION 'joint_capacity' USING ERRCODE='P0001'; END IF;
    admission_minute := NEW.created_at/60*60;
    INSERT INTO eth.faucet_session_admission(asset_id,minute,count) VALUES(a.id,admission_minute,1)
    ON CONFLICT(asset_id,minute) DO UPDATE SET count=eth.faucet_session_admission.count+1
    WHERE eth.faucet_session_admission.count < (a.policy->>'sessions_per_minute')::integer;
    IF NOT FOUND THEN RAISE EXCEPTION 'joint_overloaded' USING ERRCODE='P0001'; END IF;
    INSERT INTO eth.faucet_sessions(id,asset_id,recipient,token_digest,created_at)
    VALUES(NEW.id,a.id,NEW.recipient,NEW.token_digest,NEW.created_at);
    INSERT INTO public.faucet_joint_sessions(id) VALUES(NEW.id);
    RETURN NEW;
END $$;
CREATE TRIGGER joint_session AFTER INSERT ON eqty.faucet_sessions
FOR EACH ROW EXECUTE FUNCTION public.joint_session_created();

CREATE FUNCTION public.joint_challenge_created() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE a eth.faucet_assets%ROWTYPE; p jsonb; reward numeric; cost numeric; at_time bigint;
        quote_period bigint; window_start bigint; budget_limit numeric; day bigint;
BEGIN
    IF NOT EXISTS(SELECT 1 FROM public.faucet_joint_sessions WHERE id=NEW.session_id)
    THEN RAISE EXCEPTION 'joint_identity' USING ERRCODE='P0001'; END IF;
    SELECT * INTO STRICT a FROM eth.faucet_assets FOR UPDATE;
    p := a.payout_policy;
    reward := (NEW.envelope#>>'{challenge,native_reward,reward}')::numeric;
    at_time := (NEW.envelope#>>'{challenge,issued_at}')::bigint;
    IF (NEW.envelope#>>'{challenge,protocol_version}')::integer != 3 OR reward IS NULL
       OR NEW.envelope#>>'{challenge,native_reward,asset_id}' IS DISTINCT FROM a.id
       OR (NEW.envelope#>>'{challenge,native_reward,policy_version}')::integer != (a.policy#>>'{asset,policy_version}')::integer
       OR reward != (a.policy#>>'{asset,reward}')::numeric
       OR (NEW.envelope#>>'{challenge,difficulty}')::numeric != (a.policy#>>'{asset,difficulty}')::numeric
    THEN RAISE EXCEPTION 'joint_identity' USING ERRCODE='P0001'; END IF;
    IF a.paused OR a.payouts_paused THEN RAISE EXCEPTION 'joint_capacity' USING ERRCODE='P0001'; END IF;
    cost := reward*NEW.remaining;
    PERFORM public.joint_native_funded(cost,at_time);
    IF (SELECT count(*) FROM eth.faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling')) >= (p->>'max_pending_jobs')::integer
    THEN RAISE EXCEPTION 'joint_capacity' USING ERRCODE='P0001'; END IF;
    day := at_time/86400*86400;
    IF EXISTS(SELECT 1 FROM eth.faucet_payout_budgets b WHERE b.asset_id=a.id AND b.start_at=day
       AND (b.token_allocated+(a.policy#>>'{asset,min_payout}')::numeric > (p->>'payout_daily_allocation_limit')::numeric
       OR b.native_reserved+b.native_spent+(p->>'native_reserve_per_job')::numeric > (p->>'native_daily_allocation_limit')::numeric))
    THEN RAISE EXCEPTION 'joint_capacity' USING ERRCODE='P0001'; END IF;
    INSERT INTO eth.faucet_challenges(id,session_id,envelope,reward,remaining,expires_at)
    VALUES(NEW.id,NEW.session_id,NEW.envelope,reward,NEW.remaining,NEW.expires_at);
    FOREACH quote_period IN ARRAY ARRAY[3600::bigint,86400::bigint] LOOP
        window_start := at_time/quote_period*quote_period;
        budget_limit := (a.policy->>CASE WHEN quote_period=3600 THEN 'hour_budget' ELSE 'day_budget' END)::numeric;
        WHILE window_start < NEW.expires_at LOOP
            INSERT INTO eth.faucet_budgets(asset_id,period,start_at) VALUES(a.id,quote_period,window_start) ON CONFLICT DO NOTHING;
            UPDATE eth.faucet_budgets b SET reserved=b.reserved+cost
              WHERE b.asset_id=a.id AND b.period=quote_period AND b.start_at=window_start AND b.issued+b.reserved+cost<=budget_limit;
            IF NOT FOUND THEN RAISE EXCEPTION 'joint_capacity' USING ERRCODE='P0001'; END IF;
            INSERT INTO eth.faucet_challenge_budgets(challenge_id,asset_id,period,start_at) VALUES(NEW.id,a.id,quote_period,window_start);
            window_start := window_start+quote_period;
        END LOOP;
    END LOOP;
    UPDATE eth.faucet_assets SET challenge_reserved=challenge_reserved+cost WHERE id=a.id;
    RETURN NEW;
END $$;
CREATE TRIGGER joint_challenge AFTER INSERT ON eqty.faucet_challenges
FOR EACH ROW EXECUTE FUNCTION public.joint_challenge_created();

CREATE FUNCTION public.joint_credit_accepted() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE a eth.faucet_assets%ROWTYPE; c eth.faucet_challenges%ROWTYPE; h numeric; quote_period bigint; window_start bigint;
BEGIN
    IF NOT EXISTS(SELECT 1 FROM public.faucet_joint_sessions WHERE id=NEW.session_id)
    THEN RAISE EXCEPTION 'joint_identity' USING ERRCODE='P0001'; END IF;
    SELECT * INTO STRICT a FROM eth.faucet_assets FOR UPDATE;
    PERFORM public.joint_native_funded(0,NEW.created_at);
    SELECT * INTO STRICT c FROM eth.faucet_challenges WHERE id=NEW.challenge_id AND session_id=NEW.session_id FOR UPDATE;
    IF c.released OR c.remaining=0 OR NEW.created_at>=c.expires_at
    THEN RAISE EXCEPTION 'joint_stale' USING ERRCODE='P0001'; END IF;
    SELECT hash INTO STRICT h FROM eqty.faucet_proofs WHERE challenge_id=NEW.challenge_id AND nonce=NEW.nonce;
    INSERT INTO eth.faucet_proofs(challenge_id,nonce,hash,reward,accepted_at) VALUES(NEW.challenge_id,NEW.nonce,h,c.reward,NEW.created_at);
    INSERT INTO eth.faucet_ledger(session_id,challenge_id,nonce,amount,created_at) VALUES(NEW.session_id,NEW.challenge_id,NEW.nonce,c.reward,NEW.created_at);
    UPDATE eth.faucet_challenges SET remaining=remaining-1 WHERE id=c.id;
    UPDATE eth.faucet_assets SET liability=liability+c.reward,challenge_reserved=challenge_reserved-c.reward WHERE id=a.id;
    UPDATE eth.faucet_budgets b SET reserved=b.reserved-c.reward FROM eth.faucet_challenge_budgets cb
      WHERE cb.challenge_id=c.id AND b.asset_id=cb.asset_id AND b.period=cb.period AND b.start_at=cb.start_at;
    FOREACH quote_period IN ARRAY ARRAY[3600::bigint,86400::bigint] LOOP
        window_start:=NEW.created_at/quote_period*quote_period;
        UPDATE eth.faucet_budgets b SET issued=b.issued+c.reward WHERE b.asset_id=a.id AND b.period=quote_period AND b.start_at=window_start;
    END LOOP;
    UPDATE eth.faucet_sessions SET earned=earned+c.reward WHERE id=NEW.session_id;
    RETURN NEW;
END $$;
CREATE TRIGGER joint_credit AFTER INSERT ON eqty.faucet_ledger
FOR EACH ROW EXECUTE FUNCTION public.joint_credit_accepted();

CREATE FUNCTION public.joint_distinct_signer() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_SCHEMA='eqty' THEN
        IF EXISTS(SELECT 1 FROM eth.faucet_signers WHERE sender=NEW.sender AND chain_id=NEW.chain_id)
        THEN RAISE EXCEPTION 'joint_identity' USING ERRCODE='P0001'; END IF;
    ELSE
        IF EXISTS(SELECT 1 FROM eqty.faucet_signers WHERE sender=NEW.sender AND chain_id=NEW.chain_id)
        THEN RAISE EXCEPTION 'joint_identity' USING ERRCODE='P0001'; END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER joint_signer BEFORE INSERT OR UPDATE ON eqty.faucet_signers
FOR EACH ROW EXECUTE FUNCTION public.joint_distinct_signer();
CREATE TRIGGER joint_signer BEFORE INSERT OR UPDATE ON eth.faucet_signers
FOR EACH ROW EXECUTE FUNCTION public.joint_distinct_signer();
