import { describe, expect, it } from "bun:test";
import {
  ac,
  adminRole,
  ownerRole,
  parseTrustedOrigins,
  supervisorRole,
  warehouseManagerRole,
  workerRole,
} from "./auth";
import app from "./index";

describe("Better Auth worker & RBAC definitions", () => {
  it("parses trusted CORS origins safely", () => {
    expect(parseTrustedOrigins("http://localhost:3000, https://app.example.com ")).toEqual([
      "http://localhost:3000",
      "https://app.example.com",
    ]);
  });

  it("enforces all 5 canonical roles with least privilege", () => {
    expect(ownerRole.authorize({ warehouse: ["delete"] }).success).toBe(true);
    expect(adminRole.authorize({ warehouse: ["delete"] }).success).toBe(true);
    expect(warehouseManagerRole.authorize({ layout: ["publish"] }).success).toBe(true);
    expect(warehouseManagerRole.authorize({ warehouse: ["delete"] }).success).toBe(false);
    expect(supervisorRole.authorize({ task: ["assign"] }).success).toBe(true);
    expect(supervisorRole.authorize({ layout: ["write"] }).success).toBe(false);
    expect(workerRole.authorize({ task: ["execute"] }).success).toBe(true);
    expect(workerRole.authorize({ task: ["assign"] }).success).toBe(false);
    expect(ac.statements.inventory).toContain("transfer");
  });

  it("serves /health endpoint", async () => {
    const res = await app.request(
      "http://localhost/health",
      {},
      {
        BETTER_AUTH_SECRET: "0123456789abcdef0123456789abcdef",
        BETTER_AUTH_URL: "http://localhost:8787",
        DATABASE_URL: "postgres://postgres:postgres@localhost:5432/stockmind",
      }
    );
    expect(res.status).toBe(200);
    const body = (await res.json()) as { status: string; service: string };
    expect(body.status).toBe("ok");
    expect(body.service).toBe("stockmind-auth-worker");
  });
});
