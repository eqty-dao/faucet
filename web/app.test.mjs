import test from 'node:test';
import assert from 'node:assert/strict';
import { formatTokens, presentPolicy, fetchPolicy, fetchOverview } from './app.mjs';

const asset = () => ({ network: 'base-sepolia', chain_id: 84532, token: '0x24159513a74ca294f5367764557438d318eb7ffe', symbol: 'EQTY', decimals: 18, policy_version: 2, reward: '7', difficulty: '9007199254740993', min_payout: '10000000000000000', max_payout: '1000000000000000000', available: true });
const status = () => ({ protocol_version: 1, available: true });

test('policy amounts and difficulty preserve precision beyond Number', () => {
  const policy = presentPolicy(status(), [asset()]);
  assert.equal(policy.reward, '0.000000000000000007 test EQTY');
  assert.equal(policy.difficulty, '9007199254740993');
  assert.equal(policy.minimum, '0.01 test EQTY');
  assert.equal(policy.maximum, '1 test EQTY');
  assert.equal(formatTokens('340282366920938463463374607431768211455', 18), '340282366920938463463.374607431768211455');
  assert.equal(policy.available, true);
});

test('either paused API response prevents an available indication', () => {
  assert.equal(presentPolicy({ ...status(), available: false }, [asset()]).available, false);
  assert.equal(presentPolicy(status(), [{ ...asset(), available: false }]).available, false);
});

test('wrong network, token, precision and malformed monetary policy fail closed', () => {
  for (const change of [{ chain_id: 8453 }, { token: `0x${'07'.repeat(20)}` }, { network: 'base' }, { decimals: 6 }, { symbol: 'ETH' }, { reward: '01' }, { difficulty: '18446744073709551616' }, { min_payout: '0' }, { max_payout: '1' }, { policy_version: 0 }]) assert.throws(() => presentPolicy(status(), [{ ...asset(), ...change }]));
  assert.throws(() => presentPolicy(status(), []));
  assert.throws(() => presentPolicy(status(), [asset(), asset()]));
  assert.throws(() => formatTokens('1.5', 18));
  assert.throws(() => formatTokens('340282366920938463463374607431768211456', 18));
});

test('a later failed fetch never reuses a previous available policy', async () => {
  let online = true;
  const fetcher = async (path) => {
    if (!online) throw new Error('injected outage');
    return { ok: true, json: async () => path.endsWith('/assets') ? [asset()] : status() };
  };
  assert.equal((await fetchPolicy(fetcher)).available, true);
  online = false;
  await assert.rejects(fetchPolicy(fetcher));
  await assert.rejects(fetchPolicy(async () => ({ ok: false })));
});


test('native policy uses v2 and null contract and keeps ETH units', async () => {
  const native = { ...asset(), token: null, symbol: 'ETH', reward: '250000000000000' };
  const current = { ...status(), protocol_version: 2 };
  assert.equal(presentPolicy(current, [native], true).reward, '0.00025 test ETH');
  assert.throws(() => presentPolicy(status(), [native], true));
  assert.throws(() => presentPolicy(current, [{...native,token:asset().token}], true));
  const paths = [];
  const policy = await fetchPolicy(async (path) => {
    paths.push(path);
    return {ok:true,json:async()=>path.endsWith('/assets')?[native]:current};
  }, true);
  assert.equal(policy.minimum, '0.01 test ETH');
  assert.deepEqual(paths,['/api/v2/status','/api/v2/assets']);
});


const native = () => ({...asset(),token:null,symbol:'ETH',reward:'250000000000000'});
const jointFetch = (assets, available=true) => async(path)=>({ok:true,json:async()=>path.endsWith('/assets')?assets:{protocol_version:3,available}});
test('one joint overview validates both rewards and shared availability',async()=>{
  const result=await fetchOverview(jointFetch([asset(),native()]));
  assert.equal(result.available,true);
  assert.equal(result.eth.reward,'0.00025 test ETH');
  assert.equal((await fetchOverview(jointFetch([{...asset(),available:false},native()]))).available,false);
  assert.equal((await fetchOverview(jointFetch([asset(),native()],false))).available,false);
});
test('incomplete or inconsistent policy and outages fail closed',async()=>{
  await assert.rejects(fetchOverview(jointFetch([asset()])));
  await assert.rejects(fetchOverview(jointFetch([asset(),{...native(),difficulty:'1'}])));
  await assert.rejects(fetchOverview(async()=>{throw new Error('offline')}));
});
