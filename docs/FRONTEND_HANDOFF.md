# Frontend Handoff Package — StockMind Backend

This consolidated handoff document gives the independent frontend engineering agent everything required to integrate with the StockMind backend without reading backend source code.

---

## 1. Complete OpenAPI 3.1 Specification

- **YAML:** [`contracts/openapi.yaml`](../contracts/openapi.yaml)
- **JSON:** [`contracts/openapi.json`](../contracts/openapi.json)
- **Live Server Endpoint:** `GET /api/v1/openapi.json`
- **Generate TypeScript Client Types:**
  ```bash
  bun run contracts:ts
  # Outputs contracts/generated/api-types.d.ts via openapi-typescript
  ```

---

## 2. WebSocket Event Specification

- **JSON Schema:** [`contracts/events.schema.json`](../contracts/events.schema.json)
- **Protocol Guide:** [`docs/WEBSOCKET_PROTOCOL.md`](./WEBSOCKET_PROTOCOL.md)
- **Connection Flow:**
  1. `POST /api/v1/warehouses/{warehouse_id}/realtime-token` -> `{ ticket, expires_at, websocket_url }`
  2. `new WebSocket(`${websocket_url}&since_seq=${lastSeq}`)`
- **Event Categories:** `inventory.updated`, `inventory.reserved`, `inventory.released`, `layout.updated`, `task.assigned`, `task.accepted`, `task.completed`, `expiry.detected`, `worker.connected`, `worker.disconnected`, `worker.position.updated`.
- **Client Frames:** `ping`, `subscribe`, `position.update`, `layout.presence`.

---

## 3. Authentication Integration Guide

See [`docs/AUTHENTICATION_FLOW.md`](./AUTHENTICATION_FLOW.md) for the complete flow:
1. Frontend authenticates with **Better Auth Worker** (`/api/auth/*`) using `better-auth/client` + `organizationClient()`.
2. Frontend calls `GET /api/auth/token` to obtain a short-lived EdDSA/RS256 JWT.
3. Frontend attaches `Authorization: Bearer <jwt>` (and optional `X-Organization-Id: <uuid>`) to all `/api/v1/*` requests.
4. Inspect verified identity, authoritative role, permissions, and allowed warehouses via `GET /api/v1/me`.

---

## 4. Role & Permission Definitions

| Role | Scope | Permissions Summary |
| --- | --- | --- |
| `owner` | All org warehouses | Full permissions including `organization_delete` and `member_manage` |
| `admin` | All org warehouses | All operational, member, warehouse, layout, inventory, audit, AI, and simulation permissions |
| `warehouse_manager` | Assigned warehouses | `warehouse_write`, `layout_write`, `inventory_write/transfer/import_export`, `optimization_apply`, `task_assign/review`, `alert_manage`, `ai_document_manage`, `audit_read` |
| `supervisor` | Assigned warehouses | `task_assign/execute/review`, `inventory_write/transfer`, `alert_manage`, `pathfinding_run`, `optimization_run`, `simulation_run`, `ai_query` |
| `worker` | Assigned warehouses | `warehouse_read`, `layout_read`, `inventory_read`, `task_read/execute`, `alert_read`, `pathfinding_run`, `ai_query`, `realtime_connect` |

---

## 5. Example API Payloads & Schemas

- **Three.js-Ready Warehouse Layout:** [`contracts/examples/warehouse-layout.example.json`](../contracts/examples/warehouse-layout.example.json)
- **Route Plan + Animation Trace:** [`contracts/examples/route-plan-with-trace.example.json`](../contracts/examples/route-plan-with-trace.example.json)
- **Placement Optimization Comparison:** [`contracts/examples/placement-optimization.example.json`](../contracts/examples/placement-optimization.example.json)
- **RFC 9457 Error Payload:** [`contracts/examples/problem-details.example.json`](../contracts/examples/problem-details.example.json)

---

## 6. Warehouse Layout JSON & Three.js Coordinate Convention

- **Units:** Meters (`m`), right-handed Y-up (`x`=width, `y`=elevation, `z`=depth).
- **Anchor:** `object.position` is the **center of the object's base footprint** on its floor (`y` = bottom elevation).
- **Three.js Mesh Placement:**
  `mesh.position.set(obj.position.x, obj.position.y + obj.dimensions.height_m / 2, obj.position.z)`
  `mesh.rotation.set(degToRad(rot.x), degToRad(rot.y), degToRad(rot.z))`
- **Object Types:** `zone`, `aisle`, `rack`, `shelf`, `bin`, `entrance`, `exit`, `loading_area`, `restricted_area`, `walkable_space`, `obstacle`.

---

## 7. Sample Warehouse Datasets

- SQL seed dataset (demo organization, 4 role accounts, Bengaluru warehouse `WH-BLR-01`, categories, supplier): [`supabase/seed/0001_demo_seed.sql`](../supabase/seed/0001_demo_seed.sql)
- Layout JSON dataset: [`contracts/examples/warehouse-layout.example.json`](../contracts/examples/warehouse-layout.example.json)

---

## 8. Route Planning & Algorithm Trace Examples

- Endpoints:
  - `POST /api/v1/warehouses/{id}/routes/plan` (`algorithm`: `bfs` | `dijkstra` | `a_star`, `include_trace`: `true|false`)
  - `POST /api/v1/warehouses/{id}/routes/multi-item`
  - `POST /api/v1/warehouses/{id}/routes/benchmark`
- Response returns `path[]` (world `Point3D` waypoints terminating at adjacent accessible aisle cells), `total_distance_m`, `path_cost`, `explored_nodes`, `execution_duration_ms`, `status`, `layout_version`, and optional `trace[]` (`step`, `current`, `frontier_size`, `explored_count`, `newly_explored[]`, `frontier_snapshot[]`).

---

## 9. Error Response Documentation (RFC 9457)

All non-2xx responses return `Content-Type: application/problem+json`:
- `400` `VALIDATION_ERROR`
- `401` `UNAUTHORIZED`
- `403` `FORBIDDEN`
- `404` `NOT_FOUND`
- `409` `CONFLICT` (e.g., negative stock, task already claimed by another worker, duplicate SKU)
- `422` `UNPROCESSABLE_ENTITY` (e.g., overlapping racks, out-of-bounds object, unreachable bin)
- `429` `RATE_LIMIT_EXCEEDED`

---

## 10. Environment Configuration & URLs

- **Local Development URLs:**
  - Rust API: `http://localhost:8080/api/v1`
  - Better Auth Worker: `http://localhost:8787/api/auth`
  - Realtime WS Worker: `ws://localhost:8788/ws/warehouses/{warehouse_id}`
- **Frontend `.env` Requirements:**
  - `VITE_API_BASE_URL=http://localhost:8080`
  - `VITE_AUTH_BASE_URL=http://localhost:8787`
  - *(Do NOT configure Supabase service role keys or internal HMAC secrets in the frontend!)*
- **Production Integration:** Set `VITE_API_BASE_URL` and `VITE_AUTH_BASE_URL` to your Cloud Run / Cloudflare Workers domains (or single Cloudflare Gateway domain) and ensure frontend origin is added to backend `CORS_ALLOWED_ORIGINS`.

---

## 11. API Contract Changelog

See [`contracts/CHANGELOG.md`](../contracts/CHANGELOG.md) for all versioned contract updates.
