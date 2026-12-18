import { describe, expect, it } from "bun:test";
import { runExpiryCheckSweep, signHmacHex } from "./index";

describe("Scheduler Worker cron trigger", () => {
  it("computes deterministic bucketed execution_key and signs HMAC header", async () => {
    let capturedUrl = "";
    let capturedSig = "";
    let capturedBody = "";

    const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      capturedUrl = String(input);
      capturedSig = (init?.headers as Record<string, string>)["X-Internal-Signature"];
      capturedBody = String(init?.body ?? "");
      return Response.json({ deduplicated: false, alerts_created: 2, warehouses_scanned: 1 });
    }) as typeof fetch;

    const secret = "test-internal-secret-32-chars-minimum";
    const ts = 1_733_887_200_000;
    const res = await runExpiryCheckSweep(
      { RUST_API_URL: "http://localhost:8080", INTERNAL_SERVICE_SECRET: secret },
      ts,
      mockFetch
    );

    expect(res.status).toBe(200);
    expect(capturedUrl).toBe("http://localhost:8080/api/v1/internal/automation/expiry-check");
    const expectedSig = await signHmacHex(secret, capturedBody);
    expect(capturedSig).toBe(expectedSig);
    expect(JSON.parse(capturedBody).execution_key).toMatch(/^cron:expiry:\d+$/);
  });
});
