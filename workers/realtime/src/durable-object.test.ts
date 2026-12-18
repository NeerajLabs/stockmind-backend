import { Database } from "bun:sqlite";
import { describe, expect, it } from "bun:test";
import { WarehouseRoom } from "./index";

function createMockSqlStorage() {
  const db = new Database(":memory:");
  return {
    exec(query: string, ...bindings: unknown[]) {
      // Handle multi-statement init SQL vs parameterized single statements
      if (bindings.length === 0 && query.includes(";") && query.trim().split(";").filter((s) => s.trim()).length > 1) {
        db.exec(query);
        return { toArray: () => [], one: () => ({}) };
      }
      const stmt = db.query(query);
      const isSelect = /^\s*SELECT/i.test(query);
      if (isSelect) {
        const rows = stmt.all(...(bindings as never[])) as Record<string, unknown>[];
        return {
          toArray: () => rows,
          one: () => {
            if (rows.length !== 1) throw new Error(`Expected 1 row, got ${rows.length}`);
            return rows[0];
          },
        };
      } else {
        stmt.run(...(bindings as never[]));
        return { toArray: () => [], one: () => ({}) };
      }
    },
  };
}

function createFakeSocket(userId: string) {
  const sent: string[] = [];
  let attachment: unknown = {
    userId,
    orgId: "01950f40-0000-7000-8000-000000000001",
    warehouseId: "01950f40-1000-7000-8000-000000000001",
    role: "worker",
    categories: null,
  };
  return {
    sent,
    ws: {
      send(msg: string) {
        sent.push(msg);
      },
      serializeAttachment(val: unknown) {
        attachment = val;
      },
      deserializeAttachment() {
        return attachment;
      },
    } as unknown as WebSocket,
  };
}

describe("WarehouseRoom Durable Object SQLite & WebSocket protocol", () => {
  it("assigns monotonic seq, deduplicates event_id, and handles ping + position.update", async () => {
    const sql = createMockSqlStorage();
    const sock = createFakeSocket("usr_wrk_1");
    const mockState = {
      storage: { sql },
      blockConcurrencyWhile: async (fn: () => Promise<void>) => fn(),
      getWebSockets: () => [sock.ws],
    } as unknown as DurableObjectState;

    const room = new WarehouseRoom(mockState, {
      WAREHOUSE_ROOM: {} as DurableObjectNamespace,
      REALTIME_TICKET_SECRET: "secret",
      INTERNAL_SERVICE_SECRET: "secret",
    });

    // Wait briefly for blockConcurrencyWhile init
    await new Promise((r) => setTimeout(r, 10));

    const evt = {
      schema_version: "1.0.0",
      event_id: "01950f40-9000-7000-8000-000000000001",
      seq: null,
      category: "inventory.updated",
      organization_id: "01950f40-0000-7000-8000-000000000001",
      warehouse_id: "01950f40-1000-7000-8000-000000000001",
      actor_user_id: "usr_mgr",
      occurred_at: new Date().toISOString(),
      payload: { sku: "SKU-1", delta: -5 },
    };

    // Publish same event twice -> second must deduplicate!
    const r1 = await room.fetch(
      new Request("https://do.internal/publish", {
        method: "POST",
        body: JSON.stringify(evt),
      })
    );
    const b1 = (await r1.json()) as { seq: number; deduplicated: boolean };
    expect(b1.seq).toBe(1);
    expect(b1.deduplicated).toBe(false);

    const r2 = await room.fetch(
      new Request("https://do.internal/publish", {
        method: "POST",
        body: JSON.stringify(evt),
      })
    );
    const b2 = (await r2.json()) as { seq: number; deduplicated: boolean };
    expect(b2.seq).toBe(1);
    expect(b2.deduplicated).toBe(true);
    expect(sock.sent.length).toBe(1);

    // Client ping & explicit position.update
    await room.webSocketMessage(sock.ws, JSON.stringify({ type: "ping", ts: 12345 }));
    expect(JSON.parse(sock.sent[1]).type).toBe("pong");

    await room.webSocketMessage(
      sock.ws,
      JSON.stringify({
        type: "position.update",
        floor: 0,
        position: { x: 10.5, y: 0, z: 6.2 },
        heading_deg: 90,
      })
    );
    const posMsg = JSON.parse(sock.sent[2]);
    expect(posMsg.category).toBe("worker.position.updated");
    expect(posMsg.seq).toBe(2);
    expect(posMsg.payload.source).toBe("client_reported");
    expect(posMsg.payload.user_id).toBe("usr_wrk_1");
  });
});
