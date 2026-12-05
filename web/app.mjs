const TOKEN = '0x24159513a74ca294f5367764557438d318eb7ffe';

function integer(value, maximum = (1n << 128n) - 1n) {
  if (typeof value !== 'string' || !/^(0|[1-9][0-9]*)$/.test(value) || value.length > 39) throw new Error('Invalid policy integer');
  const number = BigInt(value);
  if (number > maximum) throw new Error('Policy integer out of range');
  return number;
}

export function formatTokens(value, decimals) {
  const number = integer(value);
  if (!Number.isInteger(decimals) || decimals < 0 || decimals > 38) throw new Error('Invalid token precision');
  if (decimals === 0) return number.toString();
  const scale = 10n ** BigInt(decimals);
  const fraction = (number % scale).toString().padStart(decimals, '0').replace(/0+$/, '');
  return `${number / scale}${fraction ? `.${fraction}` : ''}`;
}

export function presentPolicy(status, assets, native = false) {
  if (status?.protocol_version !== (native ? 2 : 1) || typeof status.available !== 'boolean' || !Array.isArray(assets) || assets.length !== 1) throw new Error('Unavailable policy');
  const asset = assets[0];
  if (asset.network !== 'base-sepolia' || asset.chain_id !== 84532 || (native ? asset.token !== null || asset.symbol !== 'ETH' : asset.token?.toLowerCase() !== TOKEN || asset.symbol !== 'EQTY') || asset.decimals !== 18) throw new Error('Service asset does not match the intended Base Sepolia EQTY deployment');
  if (typeof asset.available !== 'boolean' || !Number.isInteger(asset.policy_version) || asset.policy_version < 1 || asset.policy_version > 0xffffffff) throw new Error('Invalid policy version');
  if (integer(asset.reward) === 0n || integer(asset.difficulty, (1n << 64n) - 1n) === 0n || integer(asset.min_payout) === 0n || integer(asset.max_payout) < integer(asset.min_payout)) throw new Error('Invalid work policy');
  const available = status.available && asset.available;
  return {
    available,
    label: available ? 'Available' : 'New work temporarily paused',
    detail: available ? `Ready to earn test ${asset.symbol} on Base Sepolia.` : 'Your saved credit is kept. Check back later to continue.',
    reward: `${formatTokens(asset.reward, asset.decimals)} test ${asset.symbol}`,
    difficulty: integer(asset.difficulty).toString(),
    minimum: `${formatTokens(asset.min_payout, asset.decimals)} test ${asset.symbol}`,
    maximum: `${formatTokens(asset.max_payout, asset.decimals)} test ${asset.symbol}`,
    version: `Policy ${asset.policy_version}`,
  };
}

export async function fetchPolicy(fetcher = fetch, native = false) {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 5000);
  try {
    const read = async (path) => {
      const response = await fetcher(path, { signal: controller.signal, cache: 'no-store', credentials: 'omit', redirect: 'error' });
      if (!response.ok) throw new Error('Service unavailable');
      return response.json();
    };
    const [status, assets] = await Promise.all([read(`/api/v${native ? 2 : 1}/status`), read(`/api/v${native ? 2 : 1}/assets`)]);
    return presentPolicy(status, assets, native);
  } finally {
    controller.abort();
    clearTimeout(timeout);
  }
}

if (typeof document !== 'undefined') {
  const text = (id, value) => { document.getElementById(id).textContent = value; };
  let busy = false;
  async function refresh() {
    if (busy) return;
    busy = true;
    const selected = document.getElementById("asset-selection").value;
    try {
      const policy = await fetchPolicy(fetch, selected === "eth");
      if (selected !== document.getElementById('asset-selection').value) return;
      text('status', policy.label);
      document.getElementById('status').dataset.state = policy.available ? 'available' : 'paused';
      text('status-detail', policy.detail);
      for (const [id, value] of Object.entries({ reward: policy.reward, difficulty: policy.difficulty, minimum: policy.minimum, maximum: policy.maximum, 'policy-version': policy.version })) text(id, value);
    } catch {
      if (selected !== document.getElementById('asset-selection').value) return;
      text('status', 'Service unavailable');
      document.getElementById('status').dataset.state = 'unavailable';
      text('status-detail', 'We could not load the current service status. Please check again later.');
      for (const id of ['reward', 'difficulty', 'minimum', 'maximum']) text(id, 'Unavailable');
      text('policy-version', 'Policy unavailable');
    } finally { busy = false; if (selected !== document.getElementById("asset-selection").value) refresh(); }
  }
  document.getElementById("asset-selection").addEventListener("change", refresh);
  let feedbackTimeout;
  for (const button of document.querySelectorAll('[data-copy]')) {
    button.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(document.getElementById(button.dataset.copy).textContent.trim());
        text('copy-feedback', 'Copied to clipboard');
      } catch { text('copy-feedback', 'Clipboard unavailable. Select and copy the command above.'); }
      clearTimeout(feedbackTimeout);
      feedbackTimeout = setTimeout(() => text('copy-feedback', ''), 4000);
    });
  }
  refresh();
  setInterval(() => { if (!document.hidden) refresh(); }, 30000);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });
}
