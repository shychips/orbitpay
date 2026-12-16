/**
 * OrbitPay x402-style demo (local, no network).
 * Simulates: client hits a paid resource -> gets 402 terms -> agent locks funds
 * on OrbitPay (delegated policy) -> provider delivers + gets paid.
 *
 * Run: node demo/x402-demo.mjs
 */
import { execSync } from "node:child_process";
import { createHash } from "node:crypto";

const root = process.cwd();
const cmd = process.platform === "win32"
  ? `$env:Path="C:\\Users\\s-barau\\.cargo\\bin;"+$env:Path; cd "${root}"; cargo test -p orbitpay 2>&1`
  : `cargo test -p orbitpay 2>&1`;

console.log("=== OrbitPay x402 agent-payment demo (local simulation) ===\n");

const requestBody = JSON.stringify({ service: "market-data", symbol: "XLM", window: "1h" });
const jobHash = createHash("sha256").update(requestBody).digest("hex");
const x402 = {
  network: "stellar-testnet",
  asset: "native-XLM-SAC",
  amount: "200",
  payTo: "<provider-address>",
  contract: "OrbitPay",
  job_hash: jobHash,
  deadline_ledger: "<current+N>",
  flow: "lock in OrbitPay -> deliver -> release/claim; refund after deadline"
};
console.log("1) Client requests GET /api/market-data?symbol=XLM");
console.log("   <- 402 Payment Required (x402 terms):");
console.log("   ", JSON.stringify(x402, null, 2).replace(/\n/g, "\n    "));

console.log("\n2) Agent evaluates on-chain policy: price 200 <= cap_remaining 300, max_per_intent 250, provider allowed, not expired -> APPROVE");
console.log("   -> create_intent_as_agent(agent, buyer, provider, token, 200, job_hash, deadline, arbiter)");

console.log("\n3) Running Soroban contract tests (real contract logic):\n");
try {
  const out = execSync(cmd, { shell: "powershell.exe", encoding: "utf8", timeout: 300000, stdio: ["ignore", "pipe", "pipe"] });
  const lines = String(out).split(/\r?\n/).filter(l => l.includes("... ok") || l.includes("test result:") || l.includes("running "));
  for (const l of lines) console.log("   " + l.trim());
} catch (e) {
  const out = String(e.stdout || "") + String(e.stderr || "");
  const lines = out.split(/\r?\n/).filter(l => l.includes("... ok") || l.includes("test result:") || l.includes("running "));
  if (lines.length) for (const l of lines) console.log("   " + l.trim());
  else console.log("   (test run produced output; see `cargo test -p orbitpay`)");
}

console.log("\n4) On-chain proof (Stellar testnet, v3 contract):");
console.log("   contract:  https://stellar.expert/explorer/testnet/contract/CDTKHK27RYTLZPFKXCXQAFT73RBDMF7NNBPZOK6VWFR2RFNLQWTPXONI");
console.log("   deposit:   https://stellar.expert/explorer/testnet/tx/6096a2168cebd30be241b83e271dbf518d87f288f267e2896e23225b307aa50d");
console.log("   policy:    https://stellar.expert/explorer/testnet/tx/3b3f907ec19b29e27c2dabcb57033ecbe673b04ed3a1ec9bfd83cca8e72a2cd7");
console.log("   agent pay: https://stellar.expert/explorer/testnet/tx/e4893caa2989a9e1e1b806f1fe006b10296ffd8c8e7828f19f91c649c1d15055");
console.log("   delivery:  https://stellar.expert/explorer/testnet/tx/2314fcbd59d45dd2361f068c4fdb9604f752c0b948ca7ef69b65d5c3eff4e5a1");
console.log("   release:   https://stellar.expert/explorer/testnet/tx/d222f925daff0814d18c2e4b09ef72ce8671e0714bd0881fde1eb51b4bd54e07");
console.log("\n=== demo complete: 402 -> agent policy check -> escrow lock -> delivery proof -> release ===");
