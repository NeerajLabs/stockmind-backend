# Observability, Error Handling & Troubleshooting Runbook

---

## 1. Structured Error Contract (RFC 9457)

All error responses from `rust-api` return `Content-Type: application/problem+json` with:
- `type`, `title`, `status`, `detail`, `code` (e.g., `INSUFFICIENT_STOCK`, `FORBIDDEN`, `UNAUTHORIZED`, `CONFLICT`, `VALIDATION_ERROR`, `RATE_LIMIT_EXCEEDED`), `instance`, and `request_id`.
- Internal stack traces, SQL errors, and secrets are **never** exposed in API responses; `500 Internal Server Error` returns a safe message referencing `request_id`.

---

## 2. Logs, Correlation IDs & Metrics

- **Correlation ID:** Every request accepts or generates `X-Request-Id` (`req_<uuidv7>`), echoes it in the response header, logs it in structured JSON logs (`tracing_subscriber::fmt::layer().json()`), and writes it into `audit_logs.request_id`.
- **Health & Readiness:**
  - `GET /health` — Process liveness
  - `GET /ready` — Executes `SELECT 1` against PostgreSQL
- **Runtime & Algorithm Metrics (`GET /api/v1/metrics`):**
  - `uptime_seconds`, `total_requests`, `pathfinding_runs`, `avg_pathfinding_ms`, `optimization_runs`, `outbox_pending`, `outbox_failed`.

---

## 3. Reproducing & Investigating Common Failures

1. **Outbox Events Not Reaching WebSocket Clients (`outbox_pending` / `outbox_failed` rising):**
   - Check `REALTIME_WORKER_URL` and `INTERNAL_SERVICE_SECRET` match between `rust-api` and `workers/realtime`.
   - Inspect `SELECT id, category, attempts, last_error FROM event_outbox WHERE status != 'published' ORDER BY created_at DESC LIMIT 20;`.
2. **401 Unauthorized on Valid Better Auth Session:**
   - Verify client exchanged session for JWT via `GET /api/auth/token` and sent `Authorization: Bearer <jwt>`.
   - Verify `BETTER_AUTH_JWKS_URL`, `BETTER_AUTH_ISSUER`, and `BETTER_AUTH_AUDIENCE` match `workers/auth`.
   - Check `session` table in PostgreSQL for revocation or expiration.
3. **403 Forbidden on Warehouse Endpoint:**
   - Check `member` role (`owner`/`admin` have org-wide access; `warehouse_manager`/`supervisor`/`worker` require an entry in `warehouse_access`).
4. **422 Unprocessable on Layout Publish:**
   - Call `POST /api/v1/warehouses/{id}/layouts/validate` to inspect `errors[]` (`OVERLAPPING_OBJECTS`, `OUT_OF_BOUNDS`, `UNREACHABLE_STORAGE_LOCATION`, `INACCESSIBLE_STORAGE_LOCATION`).
