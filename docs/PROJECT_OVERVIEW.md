# StockMind — Complete Project Documentation (Start to End)

**Academic Title:** Inventory and Expiry Management System  
**Platform Name:** StockMind — Intelligent Inventory and Warehouse Management Platform (Backend)  
**Author / Organization:** NeerajLabs  
**API Version:** `/api/v1/` (OpenAPI 3.1.0)

---

## 1. Executive Summary & Vision

StockMind is a multi-tenant, API-first warehouse and expiry management backend that goes beyond basic CRUD inventory tracking. It combines:

1. **Transactional Inventory & Expiry Control:** Batch-level tracking with manufacturing/expiry dates, **FEFO (First Expired, First Out)** prioritization, atomic stock reservations, negative-stock prevention, idempotent mutations, CSV import/export, and immutable audit logs.
2. **2D/3D Spatial Digital Twin Engine:** Meter-based right-handed Y-up warehouse layouts (`zones`, `aisles`, `racks`, `shelves`, `bins`, `entrances`, `exits`, `loading_areas`, `restricted_areas`, `walkable_spaces`, `obstacles`) with layout versioning and geometric/reachability validation—ready for direct Three.js / React Three Fiber rendering.
3. **Real Computational Algorithms in Rust:** **BFS**, **Dijkstra**, and **A\*** pathfinding to adjacent accessible aisle cells (with optional step-by-step execution traces for UI animation), multi-item retrieval routing (nearest-neighbor + 2-opt), and a **Genetic Algorithm** storage placement optimizer compared against a deterministic heuristic baseline.
4. **Real-Time Edge Coordination:** **Cloudflare SQLite-backed Durable Objects** with WebSocket Hibernation, warehouse-scoped rooms, HMAC-signed 60-second connection tickets, monotonic sequence ordering, deduplication, and `since_seq` reconnection replay backed by a PostgreSQL transactional outbox.
5. **Automated Rule-Based Monitoring:** **Cloudflare Cron Triggers** running idempotent expiry and low-stock checks every 15 minutes without AI dependency.
6. **Isolated AI Inventory Intelligence:** Provider-independent natural-language querying (`none` deterministic mode, `ollama`, or `openai_compatible`) grounded in live authorized PostgreSQL queries and `pgvector` RAG over organizational documents.

---

## 2. System Architecture

```mermaid
flowchart LR
    FE["Frontend (Independent)<br/>TanStack Start + React + Three.js"]

    subgraph CF["Cloudflare Edge (Free Tier)"]
        GW["Gateway Worker<br/>workers/gateway"]
        AUTH["Better Auth Worker<br/>workers/auth<br/>(Org + Teams + JWT/JWKS)"]
        RT["Realtime Worker +<br/>WarehouseRoom DO (SQLite)<br/>workers/realtime"]
        CRON["Scheduler Cron Worker<br/>workers/scheduler (15m)"]
    end

    subgraph CR["Google Cloud Run (Always-Free Target)"]
        API["Rust Axum API<br/>services/rust-api<br/>(/api/v1/* + Compute + Outbox)"]
    end

    subgraph SB["Supabase (Free Tier)"]
        PG[("PostgreSQL 16 + pgvector<br/>Authoritative DB + RLS")]
        ST[("Supabase Storage<br/>warehouse-documents")]
    end

    FE -->|"REST /api/v1/* + Bearer JWT"| GW
    FE -->|"Auth /api/auth/*"| GW
    FE <-->|"WSS + 60s HMAC Ticket"| GW

    GW --> AUTH
    GW --> API
    GW --> RT

    AUTH -->|"Drizzle + Hyperdrive"| PG
    API -->|"SQLx Parameterized + RLS"| PG
    API -->|"Tenant-scoped uploads"| ST
    API -->|"Outbox HMAC Publish"| RT
    API -.->|"JWKS Public Key Verify"| AUTH
    CRON -->|"HMAC /internal/automation/expiry-check"| API
```

### Key Architectural Decisions
- **Single Source of Truth:** Supabase PostgreSQL holds all persistent business state. Durable Objects only manage ephemeral WebSocket room state, presence, and a rolling 500-event replay buffer.
- **Modular Rust Monorepo over Microservices:** Domain logic is cleanly separated into 6 independent Rust workspace crates (`shared`, `inventory`, `spatial`, `pathfinding`, `optimization`, `simulation`) and served by a single stateless Axum binary (`services/rust-api`), avoiding distributed-system overhead and staying within free-tier hosting limits.
- **Better Auth in TypeScript + Rust Verification:** Better Auth runs natively on Cloudflare Workers (`workers/auth`) and issues short-lived signed JWTs via its `jwt` plugin. The Rust API verifies JWT signatures via JWKS **and** checks live session validity, organization membership, role, and `warehouse_access` in PostgreSQL on every request—never trusting client-supplied role or tenant headers.

---

## 3. Technology Stack

| Layer | Technology | Role |
| --- | --- | --- |
| **Primary Backend** | Rust (`edition = "2024"`), Axum `0.8`, Tokio `1.44`, Serde | Stateless HTTP API, RBAC, transactions, outbox, compute engines |
| **Database Access** | SQLx `0.8` (runtime parameterized queries, TLS) | PostgreSQL queries, `FOR UPDATE` row locking, RLS context |
| **Database & Storage** | Supabase PostgreSQL 16 + `pgvector` + Supabase Storage | Relational truth, vector RAG chunks, tenant-isolated documents |
| **Auth & Org Mgmt** | Better Auth + Organization & JWT Plugins + Drizzle ORM + Hono | Registration, login, sessions, orgs, teams/departments, invitations, JWKS |
| **Edge & Real-Time** | Cloudflare Workers + SQLite Durable Objects + Wrangler + Bun `1.4.5` | Auth edge, WebSocket Hibernation rooms, Cron scheduler, edge gateway |
| **API Contracts** | OpenAPI 3.1.0 (`contracts/openapi.yaml`, `utoipa` `5.4`, `openapi-typescript`) | API-first schemas, `/api/v1/openapi.json`, TS client type generation |
| **Deployment** | Docker (multi-stage), Google Cloud Run, Cloudflare Workers, Supabase | Free-tier-aligned deployment (`≤ ₹1,000` academic budget) |

---

## 4. Repository Structure

```text
Backend/
├── Cargo.toml                         # Rust workspace definition
├── package.json                       # Bun workspace scripts
├── Dockerfile                         # Multi-stage Debian/Rust image for Cloud Run
├── .env.example                       # Documented environment variables (no real secrets)
├── crates/
│   ├── shared/                        # RBAC matrix, AuthContext, RFC 9457 ProblemDetails, Point3D/GridCoord, EventEnvelope
│   ├── inventory/                     # Product/Batch/Movement models, stock invariants, FEFO priority, CSV import/export
│   ├── spatial/                       # 3D objects, storage locations, layout bounds/overlap/reachability validation, grid
│   ├── pathfinding/                   # BFS, Dijkstra, A*, multi-item 2-opt routing, execution trace, benchmarks
│   ├── optimization/                  # Heuristic baseline + Genetic Algorithm placement optimizer
│   └── simulation/                    # Seeded warehouse scenario generator & algorithm comparator
├── services/rust-api/
│   ├── src/main.rs                    # Axum server, graceful shutdown, outbox background worker
│   ├── src/config.rs                  # Env config with dev defaults & prod secret validation
│   ├── src/auth.rs                    # JWKS JWT verifier, PgAuthRepository, RLS tx helper, WS ticket & HMAC signing
│   ├── src/middleware.rs              # Correlation IDs (X-Request-Id), structured JSON logs, rate limiter, CORS
│   ├── src/outbox.rs                  # Transactional outbox enqueue & Durable Object publisher
│   ├── src/ai.rs                      # Provider-independent AI & pgvector RAG grounded in live DB facts
│   ├── src/storage.rs                 # Supabase Storage uploader with file-type/size validation
│   ├── src/openapi.rs                 # Axum OpenApiRouter assembling all 47 Utoipa routes + /api/v1/openapi.json
│   ├── src/routes/                    # system, org, warehouses, spatial, inventory, compute, automation, ai
│   ├── src/bin/generate_openapi.rs    # Exports Utoipa OpenAPI JSON/YAML
│   ├── src/bin/run_benchmarks.rs      # Runs reproducible release-mode algorithm benchmarks
│   └── tests/                         # API security/contract parity tests & Postgres concurrency tests
├── workers/
│   ├── auth/                          # Better Auth + Organization + Teams + JWT Worker
│   ├── realtime/                      # SQLite-backed WarehouseRoom Durable Object + WebSocket Hibernation
│   ├── scheduler/                     # 15-minute Cloudflare Cron Trigger calling /internal/automation/expiry-check
│   └── gateway/                       # Unified edge reverse proxy + security headers
├── contracts/
│   ├── openapi.yaml & openapi.json    # Complete OpenAPI 3.1.0 contract (48 paths, 81 schemas)
│   ├── events.schema.json             # JSON Schema (2020-12) for 11 real-time event categories
│   ├── examples/                      # Layout, Route Trace, Placement Optimization, RFC 9457 Error JSON examples
│   ├── scripts/                       # OpenAPI JSON builder & openapi-typescript generator
│   └── CHANGELOG.md                   # Contract changelog
├── supabase/
│   ├── migrations/0001..0005.sql      # Full schema, indexes, pgvector, RLS policies, storage bucket
│   └── seed/0001_demo_seed.sql        # Demo org, 4 role users, WH-BLR-01 warehouse, categories, supplier
├── benchmarks/                        # Reproducible benchmark runner docs & latest_benchmark.json
├── infrastructure/                    # docker-compose.yml (pgvector/pg16 + rust-api) & cloud-run.yaml
└── docs/                              # FRONTEND_HANDOFF.md, AUTHENTICATION_FLOW.md, WEBSOCKET_PROTOCOL.md, etc.
```

---

## 5. How Every Subsystem Works (End-to-End)

### 5.1 Authentication, Multi-Tenancy & RBAC
1. Users sign up / log in / manage organizations, invitations, and departments (`team`) via **Better Auth** (`workers/auth`, `/api/auth/*`).
2. The frontend calls `GET /api/auth/token` to receive a short-lived signed JWT (`15m` TTL) containing `sub`, `email`, `sid`, and `active_organization_id`.
3. Every `/api/v1/*` request sends `Authorization: Bearer <jwt>` (and optional `X-Organization-Id`).
4. `rust-api` validates the JWT signature against Better Auth's `/api/auth/jwks`, checks `session` revocation/expiry in PostgreSQL, resolves the authoritative `role` from `member`, and loads warehouse scope from `warehouse_access`.
5. **5 Canonical Roles:**
   - `owner`: Full org-wide access including organization deletion and member management.
   - `admin`: Org-wide operational, member, warehouse, layout, inventory, audit, simulation, and AI access.
   - `warehouse_manager`: Warehouse-scoped full inventory, layout publishing, placement confirmation, tasks, alerts, and audit reads.
   - `supervisor`: Warehouse-scoped task creation/assignment/review, inventory adjustments/transfers, alerts, pathfinding, simulations, and AI queries.
   - `worker`: Warehouse-scoped read access, exclusive task acceptance/progress/completion, position updates, pathfinding, and read-only AI queries.
6. Every mutating DB transaction sets `SET LOCAL app.current_org_id` so PostgreSQL **Row-Level Security (RLS)** acts as defense-in-depth against cross-tenant leaks.

### 5.2 Inventory Management Engine
- Supports **categories**, **suppliers**, **products** (SKU, barcode, thresholds, dimensions, retrieval frequency), and **inventory batches** (manufacturing date, expiry date, `available_qty`, `reserved_qty`, `damaged_qty`, `expired_qty`).
- **Concurrency & Safety:** Adjustments, transfers, reservations, and task completions lock batch rows with `SELECT ... FOR UPDATE`, enforce `>= 0` constraints at both Rust domain and PostgreSQL `CHECK` levels, support `Idempotency-Key` headers stored in `idempotency_keys`, write immutable `stock_movements` + `audit_logs`, and enqueue `inventory.updated` / `inventory.reserved` / `inventory.released` events into `event_outbox` inside the same transaction.
- **CSV & Reports:** Bulk CSV import/export (`inventory/import-csv`, `inventory/export-csv`) and real-time aggregated reports (`inventory/report`).

### 5.3 Warehouse Spatial Management Engine
- **Coordinate System:** Meters (`m`), right-handed Y-up (`X` = width/east, `Y` = elevation/up, `Z` = depth/south). Each `SpatialObject.position` is the **bottom-center** of its footprint on its floor, making Three.js mesh placement deterministic: `y_center = pos.y + dimensions.height_m / 2`.
- **Layout Validation (`crates/spatial/src/validation.rs`):** Checks:
  - Duplicate object/location codes and valid floor numbers.
  - Non-positive dimensions or non-finite coordinates.
  - Warehouse boundary containment (`OUT_OF_BOUNDS`).
  - 3D AABB overlap detection on solid obstacles accounting for yaw rotation (`OVERLAPPING_OBJECTS`), while permitting parent-child hierarchy (shelf inside rack).
  - Grid discretization (`WarehouseGrid`) + BFS flood-fill from entrances/loading areas to guarantee every `storage_location.access_point` is reachable (`INACCESSIBLE_STORAGE_LOCATION` / `UNREACHABLE_STORAGE_LOCATION`).
- **Lifecycle:** Drafts can be created, updated, dry-run validated (`/layouts/validate`), duplicated (`/layouts/{id}/duplicate`), and atomically published (`/layouts/{id}/publish`), emitting `layout.updated`.

### 5.4 Computational Engine: Routing, Placement Optimization & Simulation
- **Pathfinding (`crates/pathfinding`):**
  - Implements **BFS**, **Dijkstra**, and **A\*** on `WarehouseGrid` with 8-directional movement, corner-cutting prevention around racks/walls, weighted costs (`aisle = 1.0`, `walkable = 1.15`), and automatic resolution to the nearest traversable cell adjacent to the destination rack/bin.
  - Returns path coordinates, `total_distance_m`, `path_cost`, `explored_nodes`, `execution_duration_ms`, `status` (`found` | `unreachable` | `invalid_start`), `layout_version`, and optional `trace[]` (`step`, `current`, `frontier_size`, `explored_count`, `newly_explored[]`, `frontier_snapshot[]`) for frontend step-by-step animation.
  - Multi-item retrieval (`routes/multi-item`) orders stops via nearest-neighbor + 2-opt tour refinement and stitches exact grid paths.
- **Placement Optimization (`crates/optimization`):**
  - Computes a **deterministic heuristic baseline** (sorting items by `retrieval_frequency × expiry_urgency` into closest feasible bins from dispatch) and runs a **Genetic Algorithm** (seeded `ChaCha8Rng`, elitism + tournament selection + crossover + mutation) optimizing distance, expiry urgency, and utilization while penalizing capacity, weight, dimension, and restriction violations.
  - Returns before-and-after metrics (`auto_applied: false`, `confirmation_required: true`). Relocations only apply after an authorized user calls `POST .../optimization/runs/{run_id}/confirm`.
- **Simulation (`crates/simulation`):**
  - Generates reproducible seeded warehouse grids, racks, worker starts, and synthetic retrieval workloads, compares BFS/Dijkstra/A* and heuristic vs GA placement, and explicitly tags outputs as `"measurement_type": "simulated_estimate"`.

### 5.5 Real-Time Coordination (`workers/realtime`)
- Browser clients request a 60-second HMAC-signed ticket from `POST /api/v1/warehouses/{id}/realtime-token` and connect to `wss://<realtime>/ws/warehouses/{id}?ticket=...&since_seq=...`.
- Each warehouse maps to a SQLite-backed `WarehouseRoom` Durable Object using the **WebSocket Hibernation API** (zero idle duration cost).
- Supports heartbeats (`ping`/`pong`), category filtering (`subscribe`), client-reported worker coordinates (`position.update` -> `worker.position.updated` with `source: "client_reported"`), collaborative layout cursors (`layout.presence`), monotonic `seq`, `event_id` deduplication, and `since_seq` replay up to 500 recent events.

### 5.6 Expiry Monitoring, FEFO & Retrieval Tasks
- `GET .../fefo-recommendations` sorts non-expired available batches by earliest `expiry_date` first.
- `workers/scheduler` fires every 15 minutes (`*/15 * * * *`), computes a deterministic bucketed `execution_key`, signs an HMAC header, and triggers `POST /api/v1/internal/automation/expiry-check` to scan upcoming expiries, expired batches, and low stock idempotently (`scheduled_executions` + `dedup_key`).
- Retrieval tasks follow a strict state machine (`pending` / `assigned` → `accepted` → `in_progress` → `completed` → `reviewed`, or `cancelled`), using an atomic SQL `UPDATE` on `/accept` so two workers can never claim the same exclusive task.

### 5.7 Isolated AI Intelligence (`services/rust-api/src/ai.rs`)
- Core inventory, spatial, and routing features run with **zero AI dependency** (`AI_PROVIDER=none`).
- `POST /api/v1/warehouses/{id}/ai/query` always executes live authorized SQL queries first (`gather_verified_warehouse_facts`) for exact stock and expiry figures, retrieves top-3 organization-scoped document excerpts via `pgvector` cosine distance (`<=>`), and passes both to Ollama, an OpenAI-compatible API, or the deterministic grounded formatter (`generated_explanation_only: true`).

---

## 6. Database Schema Overview

Migrations live in `supabase/migrations/`:
- `0001_init_extensions_and_auth.sql`: `pgcrypto`, `vector`, RLS helpers (`app.current_org_id()`, `app.current_user_id()`), Better Auth core (`user`, `session`, `account`, `verification`, `jwks`) and Organization plugin tables (`organization`, `member`, `invitation`, `team`, `teamMember`).
- `0002_warehouses_and_spatial.sql`: `warehouses`, `warehouse_access`, `warehouse_layouts`, `spatial_objects`, `storage_locations`.
- `0003_inventory_and_audit.sql`: `categories`, `suppliers`, `products`, `inventory_batches`, `stock_movements`, `stock_reservations`, `idempotency_keys`, `audit_logs`.
- `0004_tasks_alerts_outbox_ai.sql`: `retrieval_tasks`, `retrieval_task_items`, `alerts`, `scheduled_executions`, `optimization_runs`, `simulation_runs`, `event_outbox`, `ai_documents`, `ai_document_chunks` (`vector(768)`), and RLS policies across all 19 tenant tables.
- `0005_storage_policies.sql`: Creates private `warehouse-documents` bucket (10 MiB limit, allowlisted MIME types) when running on Supabase.

---

## 7. Verification & Measured Benchmark Results

### Automated Test Results
- **Rust Workspace (`cargo test --workspace`):** **16 passed, 0 failed, 1 ignored**
  - `inventory` (4/4): FEFO ordering, negative-stock & double-reservation invariants, CSV import validation, CSV export roundtrip.
  - `spatial` (2/2): Overlapping racks & out-of-bounds detection, walled-off unreachable bin detection.
  - `pathfinding` (3/3): BFS/Dijkstra/A* obstacle avoidance & trace generation, unreachable target detection, multi-item route & benchmark comparison.
  - `optimization` (1/1): Constraint satisfaction, high-frequency urgent placement, `auto_applied == false`.
  - `simulation` (1/1): Seeded reproducibility across runs.
  - `shared` (1/1): 5-role RBAC permission matrix.
  - `rust-api` unit (2/2): Zero-key deterministic AI summary, normalized 768-dim embedding.
  - `api_security_and_contracts` (2/2): `/health`, live `/api/v1/openapi.json` parity against `contracts/openapi.json`, RFC 9457 `application/problem+json` errors, expired JWT rejection, spoofed `X-Role` rejection, cross-org `403`, unassigned warehouse `403`, forged HMAC `401`.
  - `postgres_integration` (1 `#[ignore]`): Concurrent `accept` race test (requires live `DATABASE_URL`).
- **Cloudflare Workers (`bun test workers/` + `tsc --noEmit`):** **9 passed, 0 failed** (36 expectations) across `auth`, `realtime` (including SQLite `WarehouseRoom` DO monotonic `seq`, deduplication, `ping`/`pong`, `position.update`), `scheduler`, and `gateway`, with all 4 TypeScript checks passing.
- **OpenAPI Codegen (`bun run contracts:ts`):** Generated `contracts/generated/api-types.d.ts` cleanly.

### Measured Reproducible Benchmarks (`cargo run --release --bin run-benchmarks`)
Stored in `benchmarks/results/latest_benchmark.json`:

| Scenario | Algorithm | Total Distance | Explored Nodes | Execution Time |
| --- | --- | --- | --- | --- |
| `small_20x15_20tasks` (seed `1001`) | BFS | `169.78m` | `1,690` | `0.640ms` |
| `small_20x15_20tasks` (seed `1001`) | Dijkstra | `169.78m` | `1,728` | `0.668ms` |
| `small_20x15_20tasks` (seed `1001`) | **A\*** | **`169.78m`** | **`598`** | **`0.293ms`** |
| `medium_40x30_100tasks` (seed `2026`) | BFS | `2414.39m` | `47,990` | `13.078ms` |
| `medium_40x30_100tasks` (seed `2026`) | Dijkstra | `2412.00m` | `49,267` | `18.894ms` |
| `medium_40x30_100tasks` (seed `2026`) | **A\*** | **`2412.00m`** | **`19,185`** | **`8.203ms`** |
| `large_60x40_250tasks` (seed `3099`) | BFS | `10274.62m` | `307,802` | `85.850ms` |
| `large_60x40_250tasks` (seed `3099`) | Dijkstra | `10272.96m` | `310,453` | `120.244ms` |
| `large_60x40_250tasks` (seed `3099`) | **A\*** | **`10272.96m`** | **`132,172`** | **`55.096ms`** |

---

## 8. Local Setup & Production Deployment (Free-Tier / ≤ ₹1,000 Budget)

### Local Quick Start
```bash
cp .env.example .env
docker compose -f infrastructure/docker-compose.yml up -d postgres
cargo run --bin rust-api
# Optional local workers:
bun install
bun run auth:dev
bun run realtime:dev
bun run scheduler:dev
```

### Production Targets & Guardrails
- **Supabase Free:** 500 MB PostgreSQL, 1 GB Storage, 5 GB uncached egress.
- **Cloudflare Workers Free:** 100,000 req/day, SQLite-backed Durable Objects (13,000 GB-s/day, 5 GB storage, WebSocket Hibernation).
- **Google Cloud Run Always-Free:** `minScale: 0`, `maxScale: 2`, `1 vCPU`, `512Mi` RAM, `30s` timeout (`infrastructure/cloud-run.yaml`), staying within 2M req/month, 180k vCPU-s, 360k GiB-s.
- **Hard Workload Limits:** Max `250,000` grid cells, `500` optimization items, `200` GA generations, `1,000` simulation tasks, and `5 MiB` API request bodies.

---

## 9. Related Documentation Index

- **Frontend Handoff Package:** [`docs/FRONTEND_HANDOFF.md`](./FRONTEND_HANDOFF.md)
- **Authentication & RBAC Flow:** [`docs/AUTHENTICATION_FLOW.md`](./AUTHENTICATION_FLOW.md)
- **WebSocket & Durable Object Protocol:** [`docs/WEBSOCKET_PROTOCOL.md`](./WEBSOCKET_PROTOCOL.md)
- **Deployment & Cost Control:** [`docs/DEPLOYMENT_AND_COST.md`](./DEPLOYMENT_AND_COST.md)
- **Observability & Troubleshooting Runbook:** [`docs/OBSERVABILITY_AND_RUNBOOK.md`](./OBSERVABILITY_AND_RUNBOOK.md)
- **Implementation Tracker:** [`docs/IMPLEMENTATION_STATUS.md`](./IMPLEMENTATION_STATUS.md)
