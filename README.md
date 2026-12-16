# OrbitPay

**Stellar Hacks: Full Orbit (2026) submission** — an on-chain escrow for agent-to-service payments on Stellar (Soroban).

OrbitPay lets a buyer (human or AI agent) lock funds for a specific job/request, lets the provider submit delivery proof and get paid, and guarantees a refund after a deadline. It is built for pay-per-request / x402-style agent flows where autonomous clients need a safe, verifiable way to pay.

## Why (agent payments / x402 gap)
Plain x402 pays upfront: an agent hits a paid API, pays, and hopes the service delivers. OrbitPay adds the missing safety layer: the agent locks funds on-chain against a `job_hash` (the exact request), the provider delivers proof, and funds settle or auto-refund by rule — no trust, no custody.

## What makes it different
- **Job-bound intents:** each payment is bound to a `job_hash` (e.g. SHA-256 of the request) so payment reconciles to the exact deliverable.
- **Delivery proof + anti-ghosting:** provider submits a `deliverable_hash` (`submit_delivery`); buyer can `release`, or the provider can `claim` after the review window if the buyer goes silent.
- **On-chain agent spend policy (not just a cap):** `set_policy` sets `cap_remaining`, `max_per_intent`, `expiry_ledger`, and an optional provider allowlist. `create_intent_as_agent` enforces all of it on-chain (no per-intent buyer auth) — a budgeted, expiring, scoped agent wallet policy.
- **On-chain provider reputation:** contract tracks per-provider settled/claimed/refunded counts and total volume, so agents can prefer reliable providers.
- **Optional arbiter resolution:** intents may name an arbiter who can `resolve` disputes to provider or buyer.
- **Real x402-style flow:** included demo runs an HTTP server that returns `402` with terms+`job_hash`; an agent pays via OrbitPay under policy, delivers, and retries to get the resource (verified on-chain).
- **Any SEP-41 token:** works with any Stellar token contract (USDC, stablecoins, native XLM wrapper, etc.).

## Status (honest)
- [x] Soroban contract implemented (`contracts/orbitpay/src/lib.rs`)
- [x] Unit tests passing (7/7): deliver+release, agent policy cap/max/expiry/allowlist, anti-ghosting claim + reputation, refund-after-deadline + reputation, arbiter resolve, double-release guard
- [x] Deployed + executed on Stellar testnet (v3: deposit, policy, agent spend, delivery proof, release, reputation read) — tx hashes below
- [x] Local x402-style demo: `node demo/x402-demo.mjs`
- [x] Real HTTP 402 -> on-chain pay -> retry demo: `node demo/x402-live.mjs` (testnet)
- [ ] Full production x402 middleware (out of scope for this hackathon slice)

## Contract API
| Function | Auth | Purpose |
|---|---|---|
| `deposit(buyer, token, amount)` | buyer | Deposit tokens into OrbitPay |
| `withdraw(buyer, token, amount)` | buyer | Withdraw idle balance |
| `set_policy(buyer, agent, token, cap_remaining, max_per_intent, expiry_ledger, provider?)` | buyer | Set delegated agent spend policy |
| `create_intent(buyer, provider, token, amount, job_hash, deadline_ledger, arbiter?)` | buyer | Lock funds for a job |
| `create_intent_as_agent(agent, buyer, provider, token, amount, job_hash, deadline_ledger, arbiter?)` | agent | Lock funds under on-chain policy |
| `submit_delivery(id, deliverable_hash, review_window_ledgers)` | provider | Anchor delivery proof, start review window |
| `release(id)` | buyer | Buyer releases delivered funds to provider |
| `claim(id)` | provider | Provider claims after review window (anti-ghosting) |
| `refund(id)` | buyer | Buyer reclaims funds after deadline (no delivery) |
| `resolve(id, to_provider)` | arbiter | Arbiter resolves dispute |
| `get_intent/get_balance/get_policy/get_reputation` | - | Read state |

Errors: `NotFound, NotOpen, NotDelivered, DeadlineNotPassed, DeadlinePassed, InvalidAmount, InsufficientBalance, InsufficientAllowance, ReviewNotPassed, PolicyExpired, ProviderNotAllowed, AmountExceedsPolicy, NoArbiter, AlreadyResolved`.

## How to run (local)

Prereqs: Rust toolchain + `wasm32v1-none` target, Stellar CLI, Node.js.

```powershell
# from repo root
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
cargo test -p orbitpay          # contract unit tests
node demo/x402-demo.mjs         # x402-style flow (local, runs real tests)
```

Build the wasm:
```powershell
stellar contract build
# output: target/wasm32v1-none/release/orbitpay.wasm
```

## Real x402 HTTP demo (Stellar testnet)
Runs a local server that returns `402 Payment Required` with OrbitPay terms; the agent pays on-chain (policy-capped), provider delivers, buyer releases, agent retries and receives the resource. Requires funded testnet identities (`demo-buyer`, `demo-agent`, `demo-provider`).

```powershell
node demo/x402-live.mjs
```

## Deploy & demo (Stellar testnet)

```powershell
stellar keys generate demo-buyer --network testnet --fund
stellar keys generate demo-provider --network testnet --fund
stellar keys generate demo-agent --network testnet --fund

stellar contract deploy --wasm target/wasm32v1-none/release/orbitpay.wasm --source demo-buyer --network testnet
# then invoke (see txs below for a real run)
```

### Deployed (testnet) — verified (v3)
- Contract ID: `CDTKHK27RYTLZPFKXCXQAFT73RBDMF7NNBPZOK6VWFR2RFNLQWTPXONI`
- Deploy tx: https://stellar.expert/explorer/testnet/tx/fa901637206eed986819eb1ce788ff5eb6d2c3f381a1602676a817b850ecedf3
- deposit tx (buyer): https://stellar.expert/explorer/testnet/tx/6096a2168cebd30be241b83e271dbf518d87f288f267e2896e23225b307aa50d
- set_policy tx (buyer delegates agent policy: cap/max/expiry/allowlist): https://stellar.expert/explorer/testnet/tx/3b3f907ec19b29e27c2dabcb57033ecbe673b04ed3a1ec9bfd83cca8e72a2cd7
- create_intent_as_agent tx (agent spends under policy, job-bound): https://stellar.expert/explorer/testnet/tx/e4893caa2989a9e1e1b806f1fe006b10296ffd8c8e7828f19f91c649c1d15055
- submit_delivery tx (provider anchors deliverable hash): https://stellar.expert/explorer/testnet/tx/2314fcbd59d45dd2361f068c4fdb9604f752c0b948ca7ef69b65d5c3eff4e5a1
- release tx (buyer releases to provider): https://stellar.expert/explorer/testnet/tx/d222f925daff0814d18c2e4b09ef72ce8671e0714bd0881fde1eb51b4bd54e07
- get_reputation (read): `{"claimed_count":0,"refunded_count":0,"settled_count":1,"total_volume":"200"}`
- Token used (native XLM SAC): `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`

Demo accounts (testnet): buyer `GA5QUYVSWB26FRVP57VSMDOD377OT2LJRNV227JYXKCGAGQXRJ7JAH4V`, agent `GCBRXOU3DVU27HF7X3JHJHX3UJ5F2WXGXI3KM2I4RLAAZDICJCS3YGC6`, provider `GDXKFQ4DY6TN62IF75OCCMJJPRXB3REX3S555L3X72X2I2LB2XGH37ZJ`.

## Architecture
```text
Agent -> GET /resource -> 402 {amount, token, job_hash, contract}
  Buyer --deposit/set_policy(cap,max,expiry,provider?)--> [OrbitPay escrow + on-chain policy]
  Agent --create_intent_as_agent(job_hash)--> policy-checked lock (cap debited)
  Provider --submit_delivery(deliverable_hash)--> anchors proof
  Buyer --release--> pays provider   OR   Provider --claim after window--> anti-ghosting
  Arbiter --resolve(to_provider)--> dispute resolution (optional)
  Agent -> GET /resource + X-Payment-Intent -> 200 (server verifies on-chain)
  (no delivery by deadline) Buyer --refund--> reclaim
  [contract tracks provider reputation: settled/claimed/refunded/volume]
```

## Security / honesty notes
- Funds are held by the contract; release/refund/resolve are mutually exclusive and single-use (status guards).
- Agent spend is constrained on-chain by policy (cap, per-intent max, expiry, optional provider allowlist).
- Deadlines use ledger sequence numbers; claim requires passing the review window.
- `job_hash` / `deliverable_hash` are off-chain agreement anchors (not content-verified on-chain) — the contract enforces payment safety, not deliverable correctness.
- No secrets committed. Uses Soroban SDK `token` interface (SEP-41 compatible).

## License
MIT
