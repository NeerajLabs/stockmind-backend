# Deployment, Quotas & Cost Control Guide

**Target Budget:** ≤ ₹1,000 total academic deployment cost (₹0 target operating strictly within free-tier allowances).

---

## 1. Verified Free-Tier Quotas & Guardrails

| Platform | Component | Free Tier Allowance | Configured Guardrails |
| --- | --- | --- | --- |
| **Cloudflare Workers** | `auth`, `scheduler`, `gateway` | 100,000 req/day, 10ms CPU/req | Minimal bundle, per-request Hyperdrive pooling, 15-min cron (`96 req/day`) |
| **Cloudflare Durable Objects** | `realtime` (`WarehouseRoom`) | **SQLite-backed only**, 100k req/day, 13,000 GB-s/day, 5 GB storage | Uses `new_sqlite_classes` + **WebSocket Hibernation API** (`0 GB-s` when idle), retains max 500 events/room |
| **Google Cloud Run** | `rust-api` | 2M req/month, 180k vCPU-s, 360k GiB-s, 1 GB Tier-1 egress *(Billing account card verification required; $300 trial credit for new accounts)* | `minScale=0`, `maxScale=2`, `1 vCPU`, `512Mi` RAM, `concurrency=80`, `DB_MAX_CONNECTIONS=5` |
| **Supabase Free** | PostgreSQL + `pgvector` + Storage | 500 MB DB, 1 GB Storage, 5 GB uncached egress, 2 active projects, auto-pauses after 7 days inactivity | Normalized schema, bounded `event_outbox` & `event_log` retention, 10 MiB max file upload |

---

## 2. Critical Cost-Protection Warnings

1. **Billing alerts do NOT stop charges automatically.** Always enforce hard caps:
   - Cloud Run: `maxScale = 2`, `timeoutSeconds = 30`, `MAX_PATHFINDING_GRID_CELLS = 250000`, `MAX_OPTIMIZATION_ITEMS = 500`, `MAX_SIMULATION_TASKS = 1000`.
   - Cloudflare: Stay on Workers Free plan (fails closed at 100k/day rather than auto-billing).
   - Supabase: Stay on Free plan (no overage auto-charges).
2. **Supabase 7-day Inactivity Auto-Pause:** Our 15-minute Cloudflare `scheduler` cron keeps academic demo environments active if desired, or unpause via the Supabase dashboard before demonstrations.
3. **Cloud Run Region:** Deploy in a Tier-1 region (`us-central1`, etc.) to stay within Always-Free pricing calculations.

---

## 3. Local Development Alternatives (₹0, Offline-Capable)

- **PostgreSQL + pgvector:** `docker compose -f infrastructure/docker-compose.yml up -d postgres` (auto-applies `supabase/migrations/*.sql`).
- **Cloudflare Workers & Durable Objects:** `bun run auth:dev`, `bun run realtime:dev`, `bun run scheduler:dev` (Miniflare local runtime via Wrangler).
- **Supabase Storage:** Automatic local logical fallback when `SUPABASE_URL` / `SUPABASE_SERVICE_ROLE_KEY` are unset.
- **AI Intelligence:** Works 100% with `AI_PROVIDER=none` (deterministic grounded responses) or local Ollama (`AI_PROVIDER=ollama`, `AI_BASE_URL=http://localhost:11434`).
