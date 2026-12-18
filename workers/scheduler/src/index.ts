export interface SchedulerEnv {
  RUST_API_URL: string;
  INTERNAL_SERVICE_SECRET: string;
}

const encoder = new TextEncoder();

export async function signHmacHex(secret: string, body: string): Promise<string> {
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const sig = await crypto.subtle.sign("HMAC", key, encoder.encode(body));
  return Array.from(new Uint8Array(sig))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export async function runExpiryCheckSweep(
  env: SchedulerEnv,
  scheduledTimeMs: number,
  fetchFn: typeof fetch = fetch
): Promise<{ status: number; body: unknown }> {
  // Deterministic 15-minute bucket key ensures duplicate cron fires are idempotent
  const bucket = Math.floor(scheduledTimeMs / (15 * 60 * 1000));
  const payload = JSON.stringify({
    execution_key: `cron:expiry:${bucket}`,
    warehouse_id: null,
  });

  const sig = await signHmacHex(env.INTERNAL_SERVICE_SECRET, payload);
  const url = `${env.RUST_API_URL.replace(/\/$/, "")}/api/v1/internal/automation/expiry-check`;

  const res = await fetchFn(url, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "X-Internal-Signature": sig,
    },
    body: payload,
  });

  const body = await res.json().catch(() => ({}));
  return { status: res.status, body };
}

export default {
  async scheduled(controller: ScheduledController, env: SchedulerEnv, ctx: ExecutionContext): Promise<void> {
    ctx.waitUntil(
      runExpiryCheckSweep(env, controller.scheduledTime).then((res) => {
        console.log(JSON.stringify({ event: "expiry_sweep", status: res.status, result: res.body }));
      })
    );
  },

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/health") {
      return Response.json({ status: "ok", service: "stockmind-scheduler-worker" });
    }
    return new Response("Not Found", { status: 404 });
  },
};
