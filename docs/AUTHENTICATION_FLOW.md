# Authentication & Authorization Flow

This document defines how the independently developed frontend authenticates users via **Better Auth** (running on Cloudflare Workers) and communicates securely with the **Rust Axum API** and **Cloudflare Durable Objects**.

---

## 1. Architecture Overview

```text
Frontend (TanStack Start)
  │
  ├─► 1. Sign up / Login / Org & Team ops ──► Better Auth Worker (/api/auth/*)
  │                                                │ (Persists user, session, org, member, team in Supabase PostgreSQL)
  │                                                ▼
  ├─► 2. Request JWT (/api/auth/token) ─────► EdDSA / RS256 signed JWT (short-lived)
  │                                                │
  ├─► 3. API Calls (Authorization: Bearer <jwt>) ─► Rust Axum API (/api/v1/*)
  │                                                ├─ Verifies JWT via JWKS (/api/auth/jwks)
  │                                                ├─ Verifies live session & org membership in PostgreSQL
  │                                                ├─ Enforces Role & Warehouse Access server-side
  │                                                └─ Sets PostgreSQL RLS transaction context
  │
  └─► 4. WebSocket Realtime
        ├─ POST /api/v1/warehouses/{warehouse_id}/realtime-token ─► Rust API issues 60s HMAC WS ticket
        └─ wss://<realtime-worker>/ws/warehouses/{warehouse_id}?ticket=<ticket> ─► Durable Object
```

---

## 2. Better Auth Endpoints (`workers/auth`)

Base URL (local): `http://localhost:8787/api/auth`  
Base URL (prod): `https://auth.<your-domain>/api/auth`

Core & Organization endpoints exposed by Better Auth:
- `POST /api/auth/sign-up/email` — User registration
- `POST /api/auth/sign-in/email` — Email/password login
- `POST /api/auth/sign-out` — Session logout & revocation
- `GET  /api/auth/get-session` — Current session & active user
- `POST /api/auth/request-password-reset` & `POST /api/auth/reset-password` — Password reset
- `GET  /api/auth/token` — Obtain short-lived JWT for Rust API `Authorization: Bearer <jwt>`
- `GET  /api/auth/jwks` — Public JWKS keys (consumed by Rust API & Realtime Worker)
- **Organization Plugin (`/api/auth/organization/*`):**
  - `POST /api/auth/organization/create` — Create organization
  - `POST /api/auth/organization/set-active` — Set active organization on session
  - `POST /api/auth/organization/invite-member` — Invite employee by email & role
  - `POST /api/auth/organization/accept-invitation` — Accept onboarding invitation
  - `POST /api/auth/organization/update-member-role` — Change member role
  - `POST /api/auth/organization/remove-member` — Remove employee
  - `POST /api/auth/organization/create-team` — Create department/team
  - `POST /api/auth/organization/add-team-member` — Assign employee to department/team

---

## 3. Roles & Server-Side Permissions

All roles are stored authoritatively in PostgreSQL (`member.role`) and warehouse scoping is stored in `warehouse_access`.

**CRITICAL SECURITY RULE:** The Rust API NEVER trusts a `role`, `user_id`, or `organization_id` supplied by the frontend without server-side verification against the signed JWT and PostgreSQL `member` / `session` tables.

| Role | Scope | Key Capabilities |
| --- | --- | --- |
| `owner` | Org-wide | Full access including org deletion, member/role management, all warehouses |
| `admin` | Org-wide | All operational, member, warehouse, layout, inventory, audit, AI, and simulation access (cannot delete org) |
| `warehouse_manager` | Assigned warehouses | Manage warehouses, publish/edit layouts, full inventory CRUD/transfers/CSV, confirm placement optimization, tasks, alerts, AI, simulations |
| `supervisor` | Assigned warehouses | Create/assign/review retrieval tasks, stock reservations, bounded adjustments, alert management, pathfinding, simulations, AI |
| `worker` | Assigned warehouses | Read inventory/layouts, accept/progress/complete assigned retrieval tasks, report position, pathfinding, read alerts, read-only AI |

---

## 4. Sending Authenticated Requests to Rust API

Every protected `/api/v1/*` request requires:
1. `Authorization: Bearer <jwt>` (from Better Auth `GET /api/auth/token`)
2. Optional `X-Organization-Id: <uuid>` (only needed if the user belongs to multiple organizations and wants to override the session's `active_organization_id`; the server verifies membership in PostgreSQL and rejects unauthorized orgs with `403 Forbidden`).

---

## 5. Cookie, CORS, and CSRF Policy

- Better Auth session cookies use `HttpOnly`, `SameSite=Lax` (or `None; Secure` in cross-origin HTTPS production), and `Secure` in production.
- Rust API `/api/v1/*` uses stateless `Authorization: Bearer <jwt>` tokens (exempt from cookie CSRF) and enforces strict CORS origin allowlisting via `CORS_ALLOWED_ORIGINS`.
- State-mutating Better Auth cookie endpoints enforce Origin/Referer verification built into Better Auth's `trustedOrigins` configuration.
