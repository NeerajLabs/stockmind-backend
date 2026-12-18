import { describe, expect, it } from "bun:test";
import { resolveUpstreamOrigin } from "./index";

describe("Gateway Worker routing", () => {
  const env = {
    AUTH_ORIGIN: "https://auth.example.com",
    REALTIME_ORIGIN: "https://rt.example.com",
    API_ORIGIN: "https://api.example.com",
  };

  it("routes /api/auth/*, /ws/*, and /api/v1/* to correct upstream origins", () => {
    expect(resolveUpstreamOrigin("/api/auth/sign-in/email", env)).toBe(env.AUTH_ORIGIN);
    expect(resolveUpstreamOrigin("/ws/warehouses/123", env)).toBe(env.REALTIME_ORIGIN);
    expect(resolveUpstreamOrigin("/api/v1/warehouses", env)).toBe(env.API_ORIGIN);
  });
});
