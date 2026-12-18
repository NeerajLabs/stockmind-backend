# StockMind — Intelligent Inventory & Warehouse Management Platform (Backend)

API-first, multi-tenant backend powered by **Rust (Axum, Tokio, SQLx, Utoipa)**, **Supabase PostgreSQL + pgvector**, **Better Auth + Organization plugin**, and **Cloudflare Workers + SQLite-backed Durable Objects**.

> **Full Project Documentation (Start to End):** [`docs/PROJECT_OVERVIEW.md`](docs/PROJECT_OVERVIEW.md)  
> **Note:** This repository contains **backend services, algorithms, contracts, and infrastructure only**. The frontend is developed independently against [`contracts/openapi.yaml`](contracts/openapi.yaml) and [`docs/FRONTEND_HANDOFF.md`](docs/FRONTEND_HANDOFF.md).

---

## Repository Layout

- `services/rust-api/` — Axum HTTP API (`/api/v1/*`), RBAC, transactions, outbox dispatcher, Supabase Storage, AI intelligence
- `crates/shared/` — Core types, RFC 9457 Problem Details, RBAC matrix, 3D/grid coordinates, event envelopes
- `crates/inventory/` — Products, batches, stock adjustment invariants, CSV import/export, FEFO prioritization
- `crates/spatial/` — 2D/3D warehouse layout model, bounds/overlap/accessibility validation, grid discretization
- `crates/pathfinding/` — BFS, Dijkstra, A*, multi-item routing, step-by-step traces, benchmarks
- `crates/optimization/` — Deterministic heuristic baseline + Genetic Algorithm storage placement optimization
- `crates/simulation/` — Seeded warehouse simulation scenarios & algorithm comparisons
- `workers/auth/` — Cloudflare Worker running Better Auth + Organization + Teams + JWT/JWKS plugins
- `workers/realtime/` — Cloudflare Worker + SQLite Durable Object (`WarehouseRoom`) WebSocket Hibernation coordinator
- `workers/scheduler/` — Cloudflare Cron Trigger for idempotent expiry & low-stock monitoring
- `workers/gateway/` — Edge reverse proxy & security header gateway
- `contracts/` — OpenAPI 3.1 (`openapi.yaml`, `openapi.json`), WebSocket `events.schema.json`, JSON examples, TypeScript typegen
- `supabase/` — PostgreSQL + `pgvector` migrations, RLS policies, and seed datasets
- `benchmarks/` — Reproducible algorithm benchmark suite
- `docs/` — Frontend handoff, auth flow, WebSocket protocol, deployment/cost guide, runbook, implementation status

---

## Quick Start (Local Development)

1. **Copy environment template:**
   ```bash
   cp .env.example .env
   ```
2. **Start PostgreSQL + pgvector (auto-runs `supabase/migrations/`):**
   ```bash
   docker compose -f infrastructure/docker-compose.yml up -d postgres
   ```
3. **Run Rust tests & API server:**
   ```bash
   cargo test --workspace
   cargo run --bin rust-api
   ```
4. **Run Cloudflare Workers locally (optional for auth/realtime/cron):**
   ```bash
   bun install
   bun run auth:dev
   bun run realtime:dev
   bun run scheduler:dev
   ```
5. **Generate TypeScript types from OpenAPI:**
   ```bash
   bun run contracts:ts
   ```
