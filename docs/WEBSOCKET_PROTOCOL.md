# WebSocket & Real-Time Coordination Protocol

Real-time coordination runs on **Cloudflare Workers + SQLite-backed Durable Objects** (`workers/realtime`) using the **WebSocket Hibernation API** to stay within Cloudflare Free Tier allowances.

Each warehouse has a dedicated Durable Object instance keyed by `warehouse:<organization_id>:<warehouse_id>`.

---

## 1. Connection & Authentication Handshake

Because browser `WebSocket` constructors cannot attach custom `Authorization` headers:

1. Frontend calls Rust API:
   ```http
   POST /api/v1/warehouses/{warehouse_id}/realtime-token
   Authorization: Bearer <better_auth_jwt>
   ```
2. Rust API verifies JWT, organization membership, `warehouse_access`, and `realtime_connect` permission, then returns:
   ```json
   {
     "ticket": "eyJ...",
     "expires_at": "2026-12-11T03:20:00Z",
     "websocket_url": "wss://realtime.stockmind.dev/ws/warehouses/01950f40-1000-7000-8000-000000000001?ticket=eyJ..."
   }
   ```
3. Frontend opens WebSocket connection:
   ```ts
   const ws = new WebSocket(`${websocket_url}&since_seq=${lastSeenSeq}`);
   ```
4. The Realtime Worker verifies the HMAC-SHA256 signature, expiration (60s TTL), `organization_id`, and `warehouse_id` of the `ticket` at the edge before upgrading and forwarding to the warehouse's Durable Object.

---

## 2. Versioned Event Envelope

All server-to-client messages (except control frames) conform to [`contracts/events.schema.json`](../contracts/events.schema.json):

```json
{
  "schema_version": "1.0.0",
  "event_id": "01950f40-8000-7000-8000-000000000001",
  "seq": 42,
  "category": "inventory.updated",
  "organization_id": "01950f40-0000-7000-8000-000000000001",
  "warehouse_id": "01950f40-1000-7000-8000-000000000001",
  "actor_user_id": "usr_123",
  "occurred_at": "2026-12-11T03:19:10.123Z",
  "payload": { ... }
}
```

### Supported Event Categories
- `inventory.updated` — Committed stock quantity changes (adjustments, transfers, receives)
- `inventory.reserved` — Committed batch reservation for a retrieval task
- `inventory.released` — Reservation released/cancelled
- `layout.updated` — Warehouse layout edited or new layout version published
- `task.assigned` — Retrieval task assigned to a worker
- `task.accepted` — Worker claimed/accepted an exclusive retrieval task
- `task.completed` — Retrieval task completed or reviewed
- `expiry.detected` — Scheduled or immediate expiry/low-stock alert generated
- `worker.connected` — Employee joined warehouse room
- `worker.disconnected` — Employee left warehouse room
- `worker.position.updated` — Client-reported employee position update (`source: "client_reported"`)

---

## 3. Client-to-Server Control Messages

Clients may send JSON frames over the WebSocket:

1. **Heartbeat (`ping`)**
   ```json
   { "type": "ping", "ts": 1733887150000 }
   ```
   Server replies: `{ "type": "pong", "ts": 1733887150000, "seq": 42 }`.
   *(Recommended interval: every 25–30 seconds.)*

2. **Topic Subscription Filter (`subscribe`)**
   ```json
   { "type": "subscribe", "categories": ["inventory.updated", "task.assigned", "layout.updated"] }
   ```
   *(By default, connections receive all categories for their warehouse.)*

3. **Explicit Worker Position Update (`position.update`)**
   ```json
   {
     "type": "position.update",
     "floor": 0,
     "position": { "x": 12.5, "y": 0.0, "z": 8.0 },
     "heading_deg": 90.0
   }
   ```
   The Durable Object validates finite bounds, stamps the authenticated `user_id`, tags `source: "client_reported"`, assigns `seq`, and broadcasts `worker.position.updated`.

4. **Collaborative Layout Editing Lock / Cursor (`layout.presence`)**
   ```json
   {
     "type": "layout.presence",
     "action": "select_object",
     "object_id": "01950f40-3000-7000-8000-000000000004",
     "cursor": { "x": 10.0, "y": 0.0, "z": 9.0 }
   }
   ```
   Ephemeral presence broadcast (`type: "layout.presence"`) to other editors in the warehouse room (note: authoritative layout saves ALWAYS go through the Rust API `PUT /api/v1/warehouses/{id}/layouts/{layout_id}` so PostgreSQL validates geometry and persists layout versions).

---

## 4. Ordering, Deduplication, and Reconnection Recovery

- **Ordering:** The Durable Object assigns a strictly monotonic integer `seq` stored in its SQLite `meta` table.
- **Deduplication:** The Durable Object persists recently seen `event_id` values in SQLite (`seen_events`) so retries from the Rust API outbox dispatcher are idempotent. Clients should also deduplicate on `event_id`.
- **Reconnection Recovery:** The Durable Object retains the most recent 500 events in its SQLite `event_log` table. On reconnect with `?ticket=...&since_seq=40`, the DO immediately replays events with `seq > 40` followed by `{ "type": "replay.complete", "latest_seq": 42 }`. If `since_seq` is older than the retained window, the server sends `{ "type": "resync.required", "latest_seq": 650 }`, signaling the frontend to refetch state via REST (`/api/v1/...`).
