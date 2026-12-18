# Frontend Integration Guide

This guide enables the frontend team to integrate immediately using the OpenAPI 3.1 contract without reading backend Rust source code.

---

## 1. API Base URL & Versioning

- **Local Rust API:** `http://localhost:8080/api/v1`
- **Local Better Auth:** `http://localhost:8787/api/auth`
- **Local Realtime WS:** `ws://localhost:8788/ws/warehouses/{warehouse_id}`
- **Interactive OpenAPI Spec:** `GET http://localhost:8080/api/v1/openapi.json` (also committed at `contracts/openapi.json` and `contracts/openapi.yaml`)

---

## 2. Strongly-Typed TypeScript Client Generation

Generate TypeScript types directly from `contracts/openapi.json`:

```bash
bun run contracts:ts
```

This generates `contracts/generated/api-types.d.ts` via `openapi-typescript`. The frontend can import those types or run `openapi-typescript` against `contracts/openapi.json` directly with `openapi-fetch` and TanStack Query.

---

## 3. Coordinate System & Three.js Mapping

All spatial coordinates use **meters (`m`)** in a **right-handed Y-up** coordinate system matching Three.js / React Three Fiber:

- `x`: Width (East-West), `[0, warehouse.width_m]`
- `y`: Elevation (Up), `[0, warehouse.height_m]`, floor `k` surface at `k * floor_height_m`
- `z`: Depth (North-South), `[0, warehouse.depth_m]`
- `object.position`: **Center of the object's base footprint** on its floor.
- **Three.js Mesh Placement:**
  ```ts
  // For a box of dimensions (width_m, height_m, depth_m):
  mesh.position.set(obj.position.x, obj.position.y + obj.dimensions.height_m / 2, obj.position.z);
  mesh.rotation.set(
    THREE.MathUtils.degToRad(obj.rotation_deg.x),
    THREE.MathUtils.degToRad(obj.rotation_deg.y),
    THREE.MathUtils.degToRad(obj.rotation_deg.z)
  );
  ```

---

## 4. Standard Conventions

- **IDs:** UUIDv7 / UUIDv4 strings (`format: uuid`) for domain entities; Better Auth string IDs for `user_id` / `session_id`.
- **Timestamps:** RFC 3339 / ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
- **Dates:** ISO-8601 Date (`YYYY-MM-DD`) for `manufacturing_date` and `expiry_date`.
- **Pagination:** `?page=1&per_page=25` (max `200`). Responses wrap items in `{ data: T[], meta: { page, per_page, total_items, total_pages } }`.
- **Errors:** All non-2xx API errors return `application/problem+json` (RFC 9457) with `type`, `title`, `status`, `detail`, `code`, `instance`, `request_id`, and optional `errors[]`.
- **Idempotency:** Sensitive mutating endpoints (`POST .../adjustments`, `POST .../transfers`, `POST .../reservations`, `POST .../tasks/{id}/complete`) accept an `Idempotency-Key` header (recommended UUIDv4 per user action).
