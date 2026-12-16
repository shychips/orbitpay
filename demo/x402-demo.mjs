/**
 * OrbitPay x402-style demo (local, no network).
 * Simulates: client hits a paid resource -> gets 402 terms -> agent locks funds
 * on OrbitPay (delegated cap) -> provider delivers + gets paid.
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

console.log("\n2) Agent evaluates policy: price 200 <= allowance cap 300 -> APPROVE");
console.log("   -> create_intent_as_agent(buyer, provider, token, 200, job_hash, deadline)");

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

console.log("\n4) On-chain proof (Stellar testnet, v2 contract):");
console.log("   contract:  https://stellar.expert/explorer/testnet/contract/CAK2YB5Q6UNW25HVU7I2NOBSW5UMHFUI6IDOAIY5UKAZFPDVFXMSV6KS");
console.log("   deploy:    https://stellar.expert/explorer/testnet/tx/d0c205a836ac63a6e3181c8adc02b778778d687e9e8e1eb4d87331d95048b90a");
console.log("   deposit:   https://stellar.expert/explorer/testnet/tx/da88251619d5b5288234bd999b2f1b23de06fdf825a859512ba90671bbdf89fd");
console.log("   allowance: https://stellar.expert/explorer/testnet/tx/4ebdf3f174c6f149fd00ba9518f166fc03353e3d2ec9038b8c57047660d3baf5");
console.log("   agent pay: https://stellar.expert/explorer/testnet/tx/a44cb9b00de5bbfa40c19198537a0a1e5582273f0faebcdb29451d20d30c8308");
console.log("   delivery:  https://stellar.expert/explorer/testnet/tx/313fac793be6623a97e006c52074a758f01ae78a43f5c740a3fd7352ecb8e213");
console.log("   release:   https://stellar.expert/explorer/testnet/tx/a4dd3dd734a9ca806a67838b88fb2f28ef9361cb576dbf14835905f68c0a155e");
console.log("\n=== demo complete: 402 -> agent cap check -> escrow lock -> delivery proof -> release ===");
