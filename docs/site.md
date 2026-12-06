# Explanation page and agent skill

`web/` contains buildless HTML, CSS and an ES module. `skills/eqty-faucet/SKILL.md` is the canonical agent document. The Rust service embeds these files and the versioned OpenAPI files, then serves `/`, `/assets/style.css`, `/assets/app.mjs`, `/skill.md`, `/openapi.json`, `/openapi-native.json`, `/openapi-joint.json` and `/robots.txt` beside its API routes. Changing a resource requires rebuilding the service; there is no separate hosted copy of the skill or deployment dependency.

The page explains CPU use, saved bearer state, retained service data, pending/confirmed payouts and one mining action that earns native ETH and test EQTY together. Its copy controls only write an explicitly selected command to the clipboard. It has no wallet connection, claim form, login, analytics, browser miner or downloaded installation script.

Joint availability, reward and minimum payout amounts come from same-origin `/api/v3/status` and `/api/v3/assets` with a five-second timeout and no credentials. The intended Base Sepolia EQTY identity is checked before displaying a policy. The joint status and both validated assets must advertise availability for an available indication; either may conservatively pause it. Failed refreshes clear the previous values and healthy indication. Amounts and difficulty retain integer precision. The page refreshes every 30 seconds while visible and when it becomes visible. It does not show a quote or promise an acceptance rate.

The EQTY token identity shown as the intended deployment is chain 84532, contract `0x24159513a74ca294f5367764557438d318eb7ffe`, symbol EQTY and 18 decimals. Economic policy numbers are never copied into HTML. An unfunded local fixture stays paused. Public domain/TLS and final live token/installation acceptance belong to EQFAUCET-6; this page source does not establish a deployed service.

Homebrew and Scoop examples match the monorepo formula/bucket paths and immutable public archives. Their metadata checks archive SHA256. Ubuntu APT examples use the signed amd64 PPA for 24.04 and 26.04, with repository changes requiring an approved administrator. The release guide records verified channel versions independently of the embedded page. Manual archive verification and provenance instructions are in the skill, alongside OS/CPU selection, bounded execution, resume, JSON and exit-code handling. Rust library and source/API/license links are directly discoverable.

Local checks:

```sh
node --test web/app.test.mjs
cargo test -p eqty-faucet-service --test persistence --locked actual_service_serves -- --ignored
```

The HTTP test requires the dedicated test PostgreSQL configuration described in [service testing](service.md). It starts the actual service and compares the embedded resources byte-for-byte with their canonical sources, verifies MIME/security headers and confirms the existing status API is unchanged. JavaScript tests exercise unavailable/mismatched policy, precision and loss of availability after a successful read. Native CLI tests cover the commands taught in the skill. Browser layout, copy controls, keyboard navigation and runtime refresh behavior are a separate visual acceptance check; do not claim that check from source inspection alone.
