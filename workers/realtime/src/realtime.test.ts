import { describe, expect, it } from "bun:test";
import worker from "./index";
import { verifyInternalHmac, verifyRealtimeTicket } from "./security";

const encoder = new TextEncoder();

async function signTicket(secret: string, claims: Record<string, unknown>): Promise<string> {
  const b64url = (bytes: Uint8Array) =>
    btoa(String.fromCharCode(...bytes))
      .replace(/\+/g, "-")
      .replace(/\//g, "_")
      .replace(/=+$/, "");

  const payloadB64 = b64url(encoder.encode(JSON.stringify(claims)));
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const sig = await crypto.subtle.sign("HMAC", key, encoder.encode(payloadB64));
  return `${payloadB64}.${b64url(new Uint8Array(sig))}`;
}

describe("Realtime Worker ticket & HMAC verification", () => {
  const secret = "dev-only-realtime-ticket-secret-change-in-prod-32b";

  it("accepts valid warehouse-scoped ticket and rejects mismatched warehouse or expired ticket", async () => {
    const wh1 = "01950f40-1000-7000-8000-000000000001";
    const wh2 = "01950f40-1000-7000-8000-000000000002";
    const now = 1_800_000_000;

    const ticket = await signTicket(secret, {
      sub: "usr_1",
      org: "01950f40-0000-7000-8000-000000000001",
      wh: wh1,
      role: "worker",
      exp: now + 60,
      jti: "jti_1",
    });

    const ok = await verifyRealtimeTicket(secret, ticket, wh1, now);
    expect(ok?.sub).toBe("usr_1");

    const wrongWh = await verifyRealtimeTicket(secret, ticket, wh2, now);
    expect(wrongWh).toBeNull();

    const expired = await verifyRealtimeTicket(secret, ticket, wh1, now + 120);
    expect(expired).toBeNull();
  });

  it("rejects unauthorized WebSocket connection without ticket", async () => {
    const req = new Request(
      "http://localhost/ws/warehouses/01950f40-1000-7000-8000-000000000001",
      { headers: { Upgrade: "websocket" } }
    );
    const res = await worker.fetch(req, {
      REALTIME_TICKET_SECRET: secret,
      INTERNAL_SERVICE_SECRET: secret,
      WAREHOUSE_ROOM: {} as DurableObjectNamespace,
    });
    expect(res.status).toBe(401);
  });

  it("verifies internal HMAC hex signature accurately", async () => {
    const body = encoder.encode('{"event_id":"123"}');
    const key = await crypto.subtle.importKey(
      "raw",
      encoder.encode(secret),
      { name: "HMAC", hash: "SHA-256" },
      false,
      ["sign"]
    );
    const sigBuf = await crypto.subtle.sign("HMAC", key, body);
    const hex = Array.from(new Uint8Array(sigBuf))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");

    expect(await verifyInternalHmac(secret, hex, body.buffer as ArrayBuffer)).toBe(true);
    expect(await verifyInternalHmac(secret, "00".repeat(32), body.buffer as ArrayBuffer)).toBe(false);
  });
});
