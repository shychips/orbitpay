# OrbitPay

**Stellar Hacks: Full Orbit (2026) submission** — an on-chain escrow for agent-to-service payments on Stellar (Soroban).

OrbitPay lets a buyer (human or AI agent) lock funds for a specific job/request, lets the provider submit delivery proof and get paid, and guarantees a refund after a deadline. It is built for pay-per-request / x402-style agent flows where autonomous clients need a safe, verifiable way to pay.

## Why (agent payments / x402 gap)
Plain x402 pays upfront: an agent hits a paid API, pays, and hopes the service delivers. OrbitPay adds the missing safety layer: the agent locks funds on-chain against a `job_hash` (the exact request), the provider delivers proof, and funds settle or auto-refund by rule — no trust, no custody.

## What makes it different
- **Job-bound intents:** each payment is bound to a `job_hash` (e.g. SHA-256 of the request) so payment reconciles to the exact deliverable.
- **Delivery proof + anti-ghosting:** provider submits a `deliverable_hash` (`submit_delivery`); buyer can `release`, or the provider can `claim` after the review window if the buyer goes silent.
- **Delegated agent budget caps:** buyer deposits funds and sets a per-agent allowance (`set_allowance`); the agent creates intents via `create_intent_as_agent` and can only spend up to that cap, without per-intent buyer auth.
- **Real x402-style flow:** included demo runs an HTTP server that returns `402` with terms+`job_hash`; an agent locks funds on OrbitPay, delivers, and retries to get the resource (verified on-chain).
- **Any SEP-41 token:** works with any Stellar token contract (USDC, stablecoins, native XLM wrapper, etc.).

## Status (honest)
- [x] Soroban contract implemented (`contracts/orbitpay/src/lib.rs`)
- [x] Unit tests passing (7/7): deliver+release, agent allowance spend/cap, anti-ghosting claim after review window, refund-after-deadline, double-release guard, early-refund guard
- [x] Deployed + executed on Stellar testnet (v2: deposit, delegated agent spend, delivery proof, release) — tx hashes below
- [x] Local x402-style demo: `node demo/x402-demo.mjs`
- [x] Real HTTP 402 -> on-chain pay -> retry demo: `node demo/x402-live.mjs` (testnet)
- [ ] Full production x402 middleware (out of scope for this hackathon slice)

## Contract API
| Function | Auth | Purpose |
|---|---|---|
| `deposit(buyer, token, amount)` | buyer | Deposit tokens into OrbitPay |
| `withdraw(buyer, token, amount)` | buyer | Withdraw idle balance |
| `set_allowance(buyer, agent, token, cap)` | buyer | Delegate a spending cap to an agent |
| `create_intent(buyer, provider, token, amount, job_hash, deadline_ledger)` | buyer | Lock funds for a job |
| `create_intent_as_agent(agent, buyer, provider, token, amount, job_hash, deadline_ledger)` | agent | Lock funds using delegated cap |
| `submit_delivery(id, deliverable_hash, review_window_ledgers)` | provider | Anchor delivery proof, start review window |
| `release(id)` | buyer | Buyer releases delivered funds to provider |
| `claim(id)` | provider | Provider claims after review window (anti-ghosting) |
| `refund(id)` | buyer | Buyer reclaims funds after deadline (no delivery) |
| `get_intent/get_balance/get_allowance` | - | Read state |

Errors: `NotFound, NotOpen, NotDelivered, DeadlineNotPassed, DeadlinePassed, InvalidAmount, InsufficientBalance, InsufficientAllowance, ReviewNotPassed`.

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
Runs a local server that returns `402 Payment Required` with OrbitPay terms; the agent pays on-chain (delegated cap), provider delivers, buyer releases, agent retries and receives the resource. Requires funded testnet identities (`demo-buyer`, `demo-agent`, `demo-provider`).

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

### Deployed (testnet) — verified (v2)
- Contract ID: `CAK2YB5Q6UNW25HVU7I2NOBSW5UMHFUI6IDOAIY5UKAZFPDVFXMSV6KS`
- Deploy tx: https://stellar.expert/explorer/testnet/tx/d0c205a836ac63a6e3181c8adc02b778778d687e9e8e1eb4d87331d95048b90a
- deposit tx (buyer): https://stellar.expert/explorer/testnet/tx/da88251619d5b5288234bd999b2f1b23de06fdf825a859512ba90671bbdf89fd
- set_allowance tx (buyer delegates agent cap): https://stellar.expert/explorer/testnet/tx/4ebdf3f174c6f149fd00ba9518f166fc03353e3d2ec9038b8c57047660d3baf5
- create_intent_as_agent tx (agent spends cap, job-bound): https://stellar.expert/explorer/testnet/tx/a44cb9b00de5bbfa40c19198537a0a1e5582273f0faebcdb29451d20d30c8308
- submit_delivery tx (provider anchors deliverable hash): https://stellar.expert/explorer/testnet/tx/313fac793be6623a97e006c52074a758f01ae78a43f5c740a3fd7352ecb8e213
- release tx (buyer releases to provider): https://stellar.expert/explorer/testnet/tx/a4dd3dd734a9ca806a67838b88fb2f28ef9361cb576dbf14835905f68c0a155e
- Token used (native XLM SAC): `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`

Demo accounts (testnet): buyer `GA5QUYVSWB26FRVP57VSMDOD377OT2LJRNV227JYXKCGAGQXRJ7JAH4V`, agent `GCBRXOU3DVU27HF7X3JHJHX3UJ5F2WXGXI3KM2I4RLAAZDICJCS3YGC6`, provider `GDXKFQ4DY6TN62IF75OCCMJJPRXB3REX3S555L3X72X2I2LB2XGH37ZJ`.

## Architecture
```text
Agent -> GET /resource -> 402 {amount, token, job_hash, contract}
  Buyer --deposit/set_allowance--> [OrbitPay escrow]
  Agent --create_intent_as_agent(job_hash)--> locks funds (cap debited)
  Provider --submit_delivery(deliverable_hash)--> anchors proof
  Buyer --release--> pays provider   OR   Provider --claim after window--> anti-ghosting
  Agent -> GET /resource + X-Payment-Intent -> 200 (server verifies on-chain)
  (no delivery by deadline) Buyer --refund--> reclaim
```

## Security / honesty notes
- Funds are held by the contract; release/refund are mutually exclusive and single-use (status guards).
- Deadlines use ledger sequence numbers; claim requires passing the review window.
- `job_hash` / `deliverable_hash` are off-chain agreement anchors (not content-verified on-chain) — the contract enforces payment safety, not deliverable correctness.
- No secrets committed. Uses Soroban SDK `token` interface (SEP-41 compatible).

## License
MIT
