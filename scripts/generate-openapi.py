#!/usr/bin/env python3
"""Generate the reviewed protocol-v1 OpenAPI contract; not a running service."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
S = {}
def ref(name): return {'$ref': '#/components/schemas/'+name}
def obj(name, props):
    S[name] = {'type':'object','additionalProperties':False,'required':list(props),'properties':props}
def array(name): return {'type':'array','items':ref(name)}
def nullable(schema): return {'anyOf':[schema,{'type':'null'}]}
text={'type':'string'}
integer={'type':'integer','minimum':0,'maximum':9007199254740991}
boolean={'type':'boolean'}
S['Amount']={'type':'string','pattern':'^(0|[1-9][0-9]{0,38})$','description':'Unsigned u128 token base units. Values above u128::MAX are rejected.'}
S['Word']={'type':'string','pattern':'^(0|[1-9][0-9]{0,19})$','description':'Unsigned u64 in canonical decimal form. Values above u64::MAX are rejected.'}
S['Address']={'type':'string','pattern':'^0x[0-9a-fA-F]{40}$','description':'Serialized as lowercase 0x-prefixed hex.'}
S['Hash32']={'type':'string','pattern':'^0x[0-9a-fA-F]{64}$'}
S['Uuid']={'type':'string','format':'uuid'}
obj('Asset',{'id':text,'network':text,'chain_id':integer,'token':ref('Address'),'symbol':text,'decimals':{'type':'integer','minimum':0,'maximum':38},'policy_version':integer,'reward':ref('Amount'),'difficulty':ref('Word'),'min_payout':ref('Amount'),'max_payout':ref('Amount'),'auto_payout':nullable(ref('Amount')),'available':boolean,'explorer_transaction_url':text})
obj('SessionRequest',{'asset_id':text,'recipient':ref('Address')})
obj('SessionCreated',{'session_id':ref('Uuid'),'resume_token':{'type':'string','readOnly':True,'description':'Returned once; persist securely. Never log.'},'asset':ref('Asset'),'recipient':ref('Address')})
obj('Challenge',{'protocol_version':{'type':'integer','const':1},'algorithm':{'type':'string','const':'hashwx-v1'},'policy_version':integer,'session_id':ref('Uuid'),'challenge_id':ref('Uuid'),'seed':ref('Hash32'),'chain_id':integer,'token':ref('Address'),'recipient':ref('Address'),'reward':ref('Amount'),'difficulty':ref('Word'),'nonces_per_seed':{'type':'integer','const':463},'max_proofs':{'type':'integer','minimum':1,'maximum':4096},'issued_at':integer,'expires_at':integer})
obj('ChallengeEnvelope',{'challenge':ref('Challenge'),'authentication':ref('Hash32')})
obj('Proof',{'challenge_id':ref('Uuid'),'nonce':ref('Word'),'hash':ref('Word')})
obj('ProofRequest',{'envelope':ref('ChallengeEnvelope'),'proof':ref('Proof')})
obj('Balance',dict.fromkeys(['earned','available','reserved','paid'],ref('Amount')))
obj('ProofAccepted',{'challenge_id':ref('Uuid'),'nonce':ref('Word'),'credited':ref('Amount'),'duplicate':boolean,'balance':ref('Balance')})
obj('PayoutRequest',{'amount':ref('Amount')})
obj('Payout',{'id':ref('Uuid'),'session_id':ref('Uuid'),'amount':ref('Amount'),'state':{'type':'string','enum':['queued','prepared','broadcast','confirmed','failed','reconciling']},'transaction_hashes':array('Hash32'),'confirmations':integer,'required_confirmations':integer,'error':nullable(text)})
obj('SessionStatus',{'session_id':ref('Uuid'),'asset':ref('Asset'),'recipient':ref('Address'),'balance':ref('Balance'),'pending_payouts':array('Payout')})
obj('ApiError',{'code':{'type':'string','enum':['invalid_request','invalid_proof','stale_challenge','duplicate_proof','unauthorized_session','insufficient_credit','capacity_exhausted','treasury_unavailable','overloaded','unsupported_asset','unsupported_version','payout_pending','idempotency_conflict','internal']},'message':text,'retry_after_seconds':nullable(integer)})
obj('ServiceStatus',{'protocol_version':integer,'available':boolean,'message':text})
obj('Health',{'status':text})
obj('BuildInfo',{'version':text,'source_revision':text,'protocol_version':integer})
paths={}
def endpoint(method,path,summary,response,request=None,public=False,created=False):
    success='201' if created else '200'
    responses={success:{'description':'Success','content':{'application/json':{'schema':response}}}}
    for code in ['400','401','404','409','429','503','500']:
        responses[code]={'description':'Structured API error; retry only according to code and retry_after_seconds.','content':{'application/json':{'schema':ref('ApiError')}}}
    operation={'operationId':method+'_'+path.replace('/','_').replace('{','').replace('}',''),'summary':summary,'responses':responses,'security':[] if public else [{'sessionBearer':[]}]}
    params=[]
    for name in ['session_id','payout_id']:
        if '{'+name+'}' in path:params.append({'name':name,'in':'path','required':True,'schema':ref('Uuid')})
    if method=='post' and path.endswith('/payouts'):
        params.append({'name':'Idempotency-Key','in':'header','required':True,'schema':ref('Uuid'),'description':'Persist before submission. Reuse only with identical amount/session; conflict is rejected.'})
    if params:operation['parameters']=params
    if request:operation['requestBody']={'required':True,'content':{'application/json':{'schema':ref(request)}}}
    paths.setdefault(path,{})[method]=operation
endpoint('get','/assets','Advertised assets/policy; check availability before mining.',array('Asset'),public=True)
endpoint('get','/status','Public operational status.',ref('ServiceStatus'),public=True)
endpoint('get','/health/live','Process liveness.',ref('Health'),public=True)
endpoint('get','/health/ready','Dependency readiness.',ref('Health'),public=True)
endpoint('get','/build','Executable version and corresponding source revision.',ref('BuildInfo'),public=True)
endpoint('post','/sessions','Create recipient-bound session; return bearer credential once.',ref('SessionCreated'),'SessionRequest',public=True,created=True)
endpoint('get','/sessions/{session_id}','Read durable balances and pending payouts.',ref('SessionStatus'))
endpoint('post','/sessions/{session_id}/challenges','Issue immutable policy with reserved capacity for max_proofs.',ref('ChallengeEnvelope'),created=True)
endpoint('post','/sessions/{session_id}/proofs','Verify/credit atomically. Identical retry returns original credited amount and duplicate=true; never credits twice.',ref('ProofAccepted'),'ProofRequest')
endpoint('post','/sessions/{session_id}/payouts','Atomically reserve credit; duplicate idempotency key returns the same payout.',ref('Payout'),'PayoutRequest',created=True)
endpoint('get','/sessions/{session_id}/payouts/{payout_id}','Read durable payout status; only confirmed means settled.',ref('Payout'))
spec={'openapi':'3.1.0','info':{'title':'EQTY Faucet','version':'1.0.0','description':'V1 test EQTY ERC-20 only. No native gas distribution. Requires persistent budget reservations and exactly-once credit/payout semantics.'},'servers':[{'url':'https://faucet.eqty.me/api/v1'}],'paths':paths,'components':{'securitySchemes':{'sessionBearer':{'type':'http','scheme':'bearer','description':'Opaque session resume token. Never send to another origin or follow redirects with it.'}},'schemas':S}}
(ROOT/'docs/openapi.json').write_text(json.dumps(spec,indent=2)+'\n')
print('Wrote docs/openapi.json')

import copy
native = copy.deepcopy(spec)
native['info']['version'] = '2.0.0'
native['info']['description'] = 'Native Base Sepolia ETH only. Separate sessions and domain-separated proof-of-work; token is null, never a contract sentinel.'
native['servers'] = [{'url':'https://faucet.eqty.me/api/v2'}]
for name in ['Asset','Challenge']:
    native['components']['schemas'][name]['properties']['token'] = {'type':'null','description':'Native ETH, not an ERC20 contract.'}
native['components']['schemas']['Challenge']['properties']['protocol_version']['const'] = 2
(ROOT/'docs/openapi-native.json').write_text(json.dumps(native,indent=2)+'\n')

# Joint mining keeps native status/payout responses and binds both rewards in v3 work.
joint = copy.deepcopy(spec)
joint['info']['version'] = '3.0.0'
joint['info']['description'] = 'One verified proof credits Base Sepolia ETH and test EQTY in one database transaction. Sessions/status/proof responses report ETH; read the paired EQTY balance and payouts at /api/v1/sessions/{session_id} with the same bearer token. Existing legacy sessions retain status/payout access; new legacy mining is disabled.'
joint['servers'] = [{'url':'https://faucet.eqty.me/api/v3'}]
schemas = joint['components']['schemas']
schemas['Asset']['properties']['token'] = nullable(ref('Address'))
schemas['Challenge']['properties']['protocol_version']['const'] = 3
schemas['NativeReward'] = {'type':'object','additionalProperties':False,'required':['asset_id','policy_version','reward'],'properties':{'asset_id':{'type':'string','pattern':'^[A-Za-z0-9_-]{1,80}$'},'policy_version':{'type':'integer','minimum':1,'maximum':4294967295},'reward':ref('Amount')}}
schemas['Challenge']['properties']['native_reward'] = ref('NativeReward')
schemas['Challenge']['required'].append('native_reward')
schemas['Challenge']['description'] = 'The primary reward/token/policy identify EQTY; native_reward binds the ETH reward in the same proof preimage. Session responses identify ETH.'
joint['paths']['/assets']['get']['summary'] = 'ETH and EQTY policies; joint availability requires both budgets and treasuries.'
joint['paths']['/sessions/{session_id}/proofs']['post']['summary'] = 'Credit both ledgers atomically, return ETH credit/balance. Retry is idempotent for both assets.'
(ROOT/'docs/openapi-joint.json').write_text(json.dumps(joint,indent=2)+'\n')
