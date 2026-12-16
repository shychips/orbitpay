/**
 * Real x402-style HTTP demo on Stellar testnet.
 * - Server returns 402 with OrbitPay payment terms (job_hash bound to request).
 * - Agent pays via OrbitPay (delegated cap) and retries with X-Payment-Intent id.
 * - Server verifies the intent on-chain (settled/released + job_hash match) then returns the resource.
 *
 * Prereqs: stellar CLI + funded identities demo-buyer/demo-agent/demo-provider (see README).
 * Run: node demo/x402-live.mjs
 */
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import http from "node:http";

const CONTRACT = process.env.ORBITPAY_CONTRACT || "CAK2YB5Q6UNW25HVU7I2NOBSW5UMHFUI6IDOAIY5UKAZFPDVFXMSV6KS";
const TOKEN = process.env.ORBITPAY_TOKEN || "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
const NETWORK = process.env.STELLAR_NETWORK || "testnet";
const AMOUNT = 200;

function sh(cmd, args) {
  const r = spawnSync(cmd, args, { encoding: "utf8", shell: process.platform === "win32" });
  if (r.status !== 0) throw new Error((r.stdout || "") + (r.stderr || ""));
  return (r.stdout || "").trim();
}
function stellar(args) { return sh("stellar", args); }
function addr(name) { return stellar(["keys", "address", name]); }

const buyer = addr("demo-buyer");
const agent = addr("demo-agent");
const provider = addr("demo-provider");

function jobHashFor(path) {
  return createHash("sha256").update(`GET ${path}`).digest("hex");
}

function getIntent(id) {
  const out = stellar(["contract", "invoke", "--id", CONTRACT, "--source", "demo-buyer", "--network", NETWORK, "--", "get_intent", "--id", String(id)]);
  // output is a JSON-like line
  const line = out.split(/\r?\n/).find(l => l.trim().startsWith("{"));
  return JSON.parse(line);
}

const server = http.createServer(async (req, res) => {
  if (req.url !== "/api/market-data?symbol=XLM") {
    res.writeHead(404); res.end("not found"); return;
  }
  const jobHash = jobHashFor(req.url);
  const intentId = req.headers["x-payment-intent"];

  if (!intentId) {
    const terms = {
      x402: "payment-required",
      network: "stellar-testnet",
      contract: CONTRACT,
      token: TOKEN,
      pay_to_provider: provider,
      amount: String(AMOUNT),
      job_hash: jobHash,
      deadline_ledger: 90000000,
      message: "Create an OrbitPay intent (agent cap ok) for this job_hash, submit delivery, then retry with X-Payment-Intent.",
    };
    res.writeHead(402, { "content-type": "application/json" });
    res.end(JSON.stringify(terms, null, 2));
    console.log("[server] 402 Payment Required -> job_hash", jobHash.slice(0, 16) + "...");
    return;
  }

  try {
    const intent = getIntent(intentId);
    const ok = intent.job_hash === jobHash && Number(intent.amount) === AMOUNT && (intent.status === "Released" || intent.status === "Delivered");
    if (!ok) {
      res.writeHead(402, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: "payment not valid for this request", intent }));
      console.log("[server] 402 invalid payment for intent", intentId);
      return;
    }
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ ok: true, symbol: "XLM", price_usd: 0.12, ts: new Date().toISOString(), paid_via: { contract: CONTRACT, intent: intentId, status: intent.status } }, null, 2));
    console.log("[server] 200 served resource for paid intent", intentId);
  } catch (e) {
    res.writeHead(500, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: String(e.message || e) }));
  }
});

server.listen(4020, async () => {
  console.log("=== OrbitPay real x402 HTTP demo (Stellar testnet) ===");
  console.log("server:    http://127.0.0.1:4020/api/market-data?symbol=XLM");
  console.log("contract: ", CONTRACT);
  console.log("buyer:    ", buyer);
  console.log("agent:    ", agent);
  console.log("provider: ", provider);

  // Agent flow
  const url = "http://127.0.0.1:4020/api/market-data?symbol=XLM";
  console.log("\n[agent] GET", url);
  const r1 = await fetch(url);
  const terms = await r1.json();
  console.log("[agent] <-", r1.status, "terms.job_hash=", terms.job_hash.slice(0, 16) + "... amount=", terms.amount);

  console.log("[agent] ensuring deposit + allowance (idempotent-ish for demo)...");
  try { stellar(["contract","invoke","--id",CONTRACT,"--source","demo-buyer","--network",NETWORK,"--send=yes","--","deposit","--buyer",buyer,"--token",TOKEN,"--amount","1000"]); console.log("[agent] deposited 1000"); } catch(e){ console.log("[agent] deposit step note:", String(e.message).split("\n")[0]); }
  try { stellar(["contract","invoke","--id",CONTRACT,"--source","demo-buyer","--network",NETWORK,"--send=yes","--","set_allowance","--buyer",buyer,"--agent",agent,"--token",TOKEN,"--cap","500"]); console.log("[agent] allowance set 500"); } catch(e){ console.log("[agent] allowance note:", String(e.message).split("\n")[0]); }

  console.log("[agent] creating job-bound intent as agent...");
  const createOut = stellar(["contract","invoke","--id",CONTRACT,"--source","demo-agent","--network",NETWORK,"--send=yes","--","create_intent_as_agent","--agent",agent,"--buyer",buyer,"--provider",provider,"--token",TOKEN,"--amount",String(AMOUNT),"--job_hash",terms.job_hash,"--deadline_ledger","90000000"]);
  const intentId = (createOut.split(/\r?\n/).find(l => /^\d+$/.test(l.trim())) || "0").trim();
  console.log("[agent] intent created id=", intentId);

  console.log("[agent] provider submits delivery proof...");
  const deliverableHash = createHash("sha256").update("market-data-response-xlm-1h").digest("hex");
  stellar(["contract","invoke","--id",CONTRACT,"--source","demo-provider","--network",NETWORK,"--send=yes","--","submit_delivery","--id",intentId,"--deliverable_hash",deliverableHash,"--review_window_ledgers","50"]);
  console.log("[agent] delivery submitted (hash bound)");

  console.log("[agent] buyer releases payment...");
  stellar(["contract","invoke","--id",CONTRACT,"--source","demo-buyer","--network",NETWORK,"--send=yes","--","release","--id",intentId]);
  console.log("[agent] released");

  console.log("\n[agent] retry GET with X-Payment-Intent:", intentId);
  const r2 = await fetch(url, { headers: { "x-payment-intent": intentId } });
  const body = await r2.json();
  console.log("[agent] <-", r2.status);
  console.log(JSON.stringify(body, null, 2));

  console.log("\n=== done: real 402 -> on-chain OrbitPay escrow -> delivery/release -> resource served ===");
  server.close();
});
