import { verifyInternalHmac, verifyRealtimeTicket } from "./security";

export interface Env {
  WAREHOUSE_ROOM: DurableObjectNamespace;
  REALTIME_TICKET_SECRET: string;
  INTERNAL_SERVICE_SECRET: string;
}

export interface EventEnvelope {
  schema_version: string;
  event_id: string;
  seq: number | null;
  category: string;
  organization_id: string;
  warehouse_id: string;
  actor_user_id: string | null;
  occurred_at: string;
  payload: Record<string, unknown>;
}

interface SocketAttachment {
  userId: string;
  orgId: string;
  warehouseId: string;
  role: string;
  categories: string[] | null;
}

const MAX_RETAINED_EVENTS = 500;

export class WarehouseRoom implements DurableObject {
  private sql: SqlStorage;

  constructor(private state: DurableObjectState, _env: Env) {
    this.sql = state.storage.sql;
    this.state.blockConcurrencyWhile(async () => {
      this.sql.exec(`
        CREATE TABLE IF NOT EXISTS meta (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS event_log (
          seq INTEGER PRIMARY KEY,
          event_id TEXT NOT NULL UNIQUE,
          category TEXT NOT NULL,
          occurred_at TEXT NOT NULL,
          envelope_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS seen_events (
          event_id TEXT PRIMARY KEY,
          seq INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS presence (
          user_id TEXT PRIMARY KEY,
          role TEXT NOT NULL,
          connected_at TEXT NOT NULL
        );
        INSERT OR IGNORE INTO meta (key, value) VALUES ('seq', '0');
      `);
    });
  }

  private nextSeq(): number {
    const row = this.sql.exec(`SELECT value FROM meta WHERE key = 'seq'`).one();
    const next = Number(row.value) + 1;
    this.sql.exec(`UPDATE meta SET value = ? WHERE key = 'seq'`, String(next));
    return next;
  }

  private currentSeq(): number {
    const row = this.sql.exec(`SELECT value FROM meta WHERE key = 'seq'`).one();
    return Number(row.value);
  }

  private appendAndBroadcast(envelope: EventEnvelope): { seq: number; deduplicated: boolean } {
    const existing = this.sql
      .exec(`SELECT seq FROM seen_events WHERE event_id = ?`, envelope.event_id)
      .toArray();
    if (existing.length > 0) {
      return { seq: Number(existing[0].seq), deduplicated: true };
    }

    const seq = this.nextSeq();
    const stamped: EventEnvelope = { ...envelope, seq };
    const serialized = JSON.stringify(stamped);

    this.sql.exec(
      `INSERT INTO seen_events (event_id, seq) VALUES (?, ?)`,
      stamped.event_id,
      seq
    );
    this.sql.exec(
      `INSERT INTO event_log (seq, event_id, category, occurred_at, envelope_json) VALUES (?, ?, ?, ?, ?)`,
      seq,
      stamped.event_id,
      stamped.category,
      stamped.occurred_at,
      serialized
    );

    const minRetained = seq - MAX_RETAINED_EVENTS;
    if (minRetained > 0) {
      this.sql.exec(`DELETE FROM event_log WHERE seq <= ?`, minRetained);
      this.sql.exec(`DELETE FROM seen_events WHERE seq <= ?`, minRetained - 500);
    }

    for (const ws of this.state.getWebSockets()) {
      const att = ws.deserializeAttachment() as SocketAttachment | null;
      if (att?.categories && !att.categories.includes(stamped.category)) {
        continue;
      }
      try {
        ws.send(serialized);
      } catch {
        // Closed socket will be cleaned up via webSocketClose/webSocketError
      }
    }

    return { seq, deduplicated: false };
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);

    if (request.method === "POST" && url.pathname.endsWith("/publish")) {
      const envelope = (await request.json()) as EventEnvelope;
      const result = this.appendAndBroadcast(envelope);
      return Response.json({ ok: true, ...result });
    }

    if (request.headers.get("Upgrade") === "websocket") {
      const userId = request.headers.get("X-Verified-User-Id") ?? "";
      const orgId = request.headers.get("X-Verified-Org-Id") ?? "";
      const warehouseId = request.headers.get("X-Verified-Warehouse-Id") ?? "";
      const role = request.headers.get("X-Verified-Role") ?? "worker";
      const sinceSeqRaw = url.searchParams.get("since_seq");
      const sinceSeq = sinceSeqRaw ? Number(sinceSeqRaw) : null;

      const pair = new WebSocketPair();
      const [client, server] = Object.values(pair);

      const attachment: SocketAttachment = {
        userId,
        orgId,
        warehouseId,
        role,
        categories: null,
      };

      this.state.acceptWebSocket(server, [userId]);
      server.serializeAttachment(attachment);

      this.sql.exec(
        `INSERT OR REPLACE INTO presence (user_id, role, connected_at) VALUES (?, ?, ?)`,
        userId,
        role,
        new Date().toISOString()
      );

      // Reconnection recovery replay if since_seq is provided
      const latestSeq = this.currentSeq();
      if (sinceSeq !== null && Number.isFinite(sinceSeq) && sinceSeq >= 0) {
        const oldestRow = this.sql.exec(`SELECT MIN(seq) AS min_seq FROM event_log`).toArray();
        const minSeq = oldestRow[0]?.min_seq !== null && oldestRow[0]?.min_seq !== undefined
          ? Number(oldestRow[0].min_seq)
          : latestSeq;

        if (sinceSeq < minSeq - 1 && latestSeq > 0) {
          server.send(JSON.stringify({ type: "resync.required", latest_seq: latestSeq }));
        } else {
          const missed = this.sql
            .exec(`SELECT envelope_json FROM event_log WHERE seq > ? ORDER BY seq ASC`, sinceSeq)
            .toArray();
          for (const row of missed) {
            server.send(String(row.envelope_json));
          }
          server.send(JSON.stringify({ type: "replay.complete", latest_seq: latestSeq }));
        }
      }

      // Broadcast worker.connected
      this.appendAndBroadcast({
        schema_version: "1.0.0",
        event_id: crypto.randomUUID(),
        seq: null,
        category: "worker.connected",
        organization_id: orgId,
        warehouse_id: warehouseId,
        actor_user_id: userId,
        occurred_at: new Date().toISOString(),
        payload: { user_id: userId, role },
      });

      return new Response(null, { status: 101, webSocket: client });
    }

    return new Response("Not Found", { status: 404 });
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    if (typeof message !== "string") return;
    const att = ws.deserializeAttachment() as SocketAttachment | null;
    if (!att) return;

    let frame: Record<string, unknown>;
    try {
      frame = JSON.parse(message) as Record<string, unknown>;
    } catch {
      ws.send(JSON.stringify({ type: "error", code: "INVALID_JSON" }));
      return;
    }

    switch (frame.type) {
      case "ping": {
        ws.send(JSON.stringify({ type: "pong", ts: frame.ts ?? Date.now(), seq: this.currentSeq() }));
        break;
      }
      case "subscribe": {
        const cats = Array.isArray(frame.categories)
          ? frame.categories.filter((c): c is string => typeof c === "string")
          : null;
        ws.serializeAttachment({ ...att, categories: cats });
        ws.send(JSON.stringify({ type: "subscribed", categories: cats }));
        break;
      }
      case "position.update": {
        const pos = frame.position as { x?: number; y?: number; z?: number } | undefined;
        const floor = typeof frame.floor === "number" ? Math.trunc(frame.floor) : 0;
        if (
          !pos ||
          typeof pos.x !== "number" ||
          typeof pos.y !== "number" ||
          typeof pos.z !== "number" ||
          !Number.isFinite(pos.x) ||
          !Number.isFinite(pos.y) ||
          !Number.isFinite(pos.z)
        ) {
          ws.send(JSON.stringify({ type: "error", code: "INVALID_POSITION" }));
          return;
        }
        this.appendAndBroadcast({
          schema_version: "1.0.0",
          event_id: crypto.randomUUID(),
          seq: null,
          category: "worker.position.updated",
          organization_id: att.orgId,
          warehouse_id: att.warehouseId,
          actor_user_id: att.userId,
          occurred_at: new Date().toISOString(),
          payload: {
            user_id: att.userId,
            floor,
            position: { x: pos.x, y: pos.y, z: pos.z },
            heading_deg: typeof frame.heading_deg === "number" ? frame.heading_deg : 0,
            source: "client_reported",
          },
        });
        break;
      }
      case "layout.presence": {
        const msg = JSON.stringify({
          type: "layout.presence",
          user_id: att.userId,
          action: frame.action ?? "cursor",
          object_id: frame.object_id ?? null,
          cursor: frame.cursor ?? null,
        });
        for (const peer of this.state.getWebSockets()) {
          if (peer !== ws) {
            try {
              peer.send(msg);
            } catch {}
          }
        }
        break;
      }
      default:
        ws.send(JSON.stringify({ type: "error", code: "UNKNOWN_MESSAGE_TYPE" }));
    }
  }

  async webSocketClose(ws: WebSocket): Promise<void> {
    const att = ws.deserializeAttachment() as SocketAttachment | null;
    if (!att) return;
    const remaining = this.state.getWebSockets(att.userId).filter((s) => s !== ws);
    if (remaining.length === 0) {
      this.sql.exec(`DELETE FROM presence WHERE user_id = ?`, att.userId);
      this.appendAndBroadcast({
        schema_version: "1.0.0",
        event_id: crypto.randomUUID(),
        seq: null,
        category: "worker.disconnected",
        organization_id: att.orgId,
        warehouse_id: att.warehouseId,
        actor_user_id: att.userId,
        occurred_at: new Date().toISOString(),
        payload: { user_id: att.userId },
      });
    }
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    await this.webSocketClose(ws);
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/health") {
      return Response.json({ status: "ok", service: "stockmind-realtime-worker" });
    }

    // Client WebSocket connection: /ws/warehouses/:warehouseId?ticket=...
    const wsMatch = url.pathname.match(/^\/ws\/warehouses\/([0-9a-fA-F-]+)$/);
    if (wsMatch) {
      if (request.headers.get("Upgrade") !== "websocket") {
        return new Response("Expected WebSocket upgrade", { status: 426 });
      }
      const warehouseId = wsMatch[1];
      const ticket = url.searchParams.get("ticket");
      if (!ticket) {
        return Response.json({ code: "MISSING_TICKET", detail: "Missing WebSocket ticket" }, { status: 401 });
      }

      const claims = await verifyRealtimeTicket(env.REALTIME_TICKET_SECRET, ticket, warehouseId);
      if (!claims) {
        return Response.json({ code: "INVALID_TICKET", detail: "Invalid or expired WebSocket ticket" }, { status: 401 });
      }

      const id = env.WAREHOUSE_ROOM.idFromName(`warehouse:${claims.org}:${warehouseId}`);
      const stub = env.WAREHOUSE_ROOM.get(id);

      const headers = new Headers(request.headers);
      headers.set("X-Verified-User-Id", claims.sub);
      headers.set("X-Verified-Org-Id", claims.org);
      headers.set("X-Verified-Warehouse-Id", warehouseId);
      headers.set("X-Verified-Role", claims.role);

      return stub.fetch(new Request(request.url, { method: request.method, headers }));
    }

    // Internal Rust API Outbox publish: POST /internal/warehouses/:warehouseId/publish
    const pubMatch = url.pathname.match(/^\/internal\/warehouses\/([0-9a-fA-F-]+)\/publish$/);
    if (pubMatch && request.method === "POST") {
      const warehouseId = pubMatch[1];
      const sig = request.headers.get("X-Internal-Signature");
      const orgId = request.headers.get("X-Organization-Id");
      if (!sig || !orgId) {
        return new Response("Unauthorized", { status: 401 });
      }

      const bodyBuf = await request.arrayBuffer();
      const valid = await verifyInternalHmac(env.INTERNAL_SERVICE_SECRET, sig, bodyBuf);
      if (!valid) {
        return new Response("Invalid signature", { status: 401 });
      }

      const id = env.WAREHOUSE_ROOM.idFromName(`warehouse:${orgId}:${warehouseId}`);
      const stub = env.WAREHOUSE_ROOM.get(id);
      return stub.fetch(
        new Request("https://do.internal/publish", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: bodyBuf,
        })
      );
    }

    return new Response("Not Found", { status: 404 });
  },
};
