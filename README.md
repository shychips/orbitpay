# OrbitPay

**Stellar Hacks: Full Orbit (2026) submission** — an on-chain escrow for agent-to-service payments on Stellar (Soroban).

OrbitPay lets a buyer (human or AI agent) lock funds for a specific job/request, lets the provider settle on delivery, and guarantees a refund after a deadline. It is designed for pay-per-request / x402-style agent flows where autonomous clients need a safe, verifiable way to pay.

## What makes it different
- **Job-bound intents:** each payment is bound to a `job_hash` (e.g. SHA-256 of the request payload) so agents can reconcile an on-chain receipt to the exact deliverable.
- **Safe agent flow:** `deposit -> create intent (locks funds) -> settle OR refund-after-deadline`. No funds move without an explicit state transition.
- **Delegated agent budget caps (edge):** a buyer can deposit funds and set a per-agent allowance (`set_allowance`); the agent then creates intents via `create_intent_as_agent` and can only spend up to that cap, without per-intent buyer auth. This maps to 2026 smart-account/agent delegation patterns.
- **Any SEP-41 token:** works with any Stellar token contract (USDC, stablecoins, etc.).

## Status (honest)
- [x] Soroban contract implemented (`contracts/orbitpay/src/lib.rs`)
- [x] Unit tests passing (6/6): happy path, agent allowance spend, allowance cap, refund-after-deadline, double-settle guard, early-refund guard
- [ ] Testnet deployment + demo tx hashes (fill in below when deployed)

## Contract API
| Function | Auth | Purpose |
|---|---|---|
| `deposit(buyer, token, amount)` | buyer | Deposit tokens into OrbitPay |
| `withdraw(buyer, token, amount)` | buyer | Withdraw idle balance |
| `set_allowance(buyer, agent, token, cap)` | buyer | Delegate a spending cap to an agent |
| `create_intent(buyer, provider, token, amount, job_hash, deadline_ledger)` | buyer | Lock funds for a job |
| `create_intent_as_agent(agent, buyer, provider, token, amount, job_hash, deadline_ledger)` | agent | Lock funds using delegated cap |
| `settle(id)` | provider | Provider claims locked funds (before deadline) |
| `refund(id)` | buyer | Buyer reclaims funds (after deadline) |
| `get_intent/get_balance/get_allowance` | - | Read state |

Errors: `NotFound, NotOpen, DeadlineNotPassed, DeadlinePassed, InvalidAmount, InsufficientBalance, InsufficientAllowance`.

## How to run (local)

Prereqs: Rust toolchain + `wasm32v1-none` target, Stellar CLI.

```powershell
# from repo root
$env:Path = "C:\Users\<you>\.cargo\bin;" + $env:Path
cargo test -p orbitpay
```

Build the wasm:
```powershell
stellar contract build
# output: target/wasm32v1-none/release/orbitpay.wasm
```

## Deploy & demo (Stellar testnet)

```powershell
# identity
stellar keys generate demo-buyer --network testnet --fund
stellar keys generate demo-provider --network testnet --fund
stellar keys generate demo-agent --network testnet --fund

# deploy
stellar contract deploy --wasm target/wasm32v1-none/release/orbitpay.wasm --source demo-buyer --network testnet

# (then invoke deposit / set_allowance / create_intent_as_agent / settle using `stellar contract invoke ...`)
```

### Deployed (testnet)
- Contract ID: `TODO`
- Deploy tx: `TODO`
- create_intent tx: `TODO`
- settle tx: `TODO`
- refund tx: `TODO`

## Architecture
```text
Buyer --deposit--> [OrbitPay contract] <--holds token-->
  |  set_allowance(agent, cap)
  Agent --create_intent_as_agent(job_hash, amount, deadline)--> locks from buyer balance (cap debited)
  Provider --settle(id)--> receives tokens (before deadline)
  Buyer --refund(id)--> reclaims to balance (after deadline) --> withdraw
```

## Security / honesty notes
- Funds are held by the contract; settlement/refund are mutually exclusive and single-use (`NotOpen` guard).
- Deadlines use ledger sequence numbers.
- `job_hash` is an off-chain agreement anchor (not verified on-chain) — the contract enforces payment safety, not deliverable correctness.
- No secrets committed. Uses Soroban SDK `token` interface (SEP-41 compatible).

## License
MIT
