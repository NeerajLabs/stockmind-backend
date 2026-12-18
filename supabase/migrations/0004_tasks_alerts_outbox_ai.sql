-- =============================================================================
-- Migration 0004: Retrieval Tasks, Alerts, Outbox, Runs, AI RAG & RLS Policies
-- =============================================================================

CREATE TABLE IF NOT EXISTS retrieval_tasks (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    assigned_to_user_id TEXT,
    created_by_user_id TEXT NOT NULL,
    reviewed_by_user_id TEXT,
    status TEXT NOT NULL CHECK (
        status IN ('pending', 'assigned', 'accepted', 'in_progress', 'completed', 'reviewed', 'cancelled')
    ),
    priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('low', 'normal', 'high', 'urgent')),
    review_approved BOOLEAN,
    review_notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_tasks_warehouse_status ON retrieval_tasks(warehouse_id, status);

CREATE TABLE IF NOT EXISTS retrieval_task_items (
    id UUID PRIMARY KEY,
    task_id UUID NOT NULL REFERENCES retrieval_tasks(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    batch_id UUID NOT NULL REFERENCES inventory_batches(id) ON DELETE CASCADE,
    location_id UUID,
    reservation_id UUID REFERENCES stock_reservations(id) ON DELETE SET NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    picked_quantity INTEGER NOT NULL DEFAULT 0 CHECK (picked_quantity >= 0)
);
CREATE INDEX IF NOT EXISTS idx_task_items_task ON retrieval_task_items(task_id);

CREATE TABLE IF NOT EXISTS alerts (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    product_id UUID REFERENCES products(id) ON DELETE CASCADE,
    batch_id UUID REFERENCES inventory_batches(id) ON DELETE CASCADE,
    alert_type TEXT NOT NULL CHECK (alert_type IN ('upcoming_expiry', 'expired_batch', 'low_stock')),
    severity TEXT NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'acknowledged', 'resolved')),
    dedup_key TEXT NOT NULL,
    message TEXT NOT NULL,
    acknowledged_by TEXT,
    resolved_by TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (warehouse_id, dedup_key)
);
CREATE INDEX IF NOT EXISTS idx_alerts_warehouse_status ON alerts(warehouse_id, status);

CREATE TABLE IF NOT EXISTS scheduled_executions (
    execution_key TEXT PRIMARY KEY,
    job_name TEXT NOT NULL,
    status TEXT NOT NULL,
    alerts_created INTEGER NOT NULL DEFAULT 0,
    executed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS optimization_runs (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    strategy TEXT NOT NULL,
    request_json JSONB NOT NULL,
    result_json JSONB NOT NULL,
    applied BOOLEAN NOT NULL DEFAULT FALSE,
    applied_by TEXT,
    applied_at TIMESTAMPTZ,
    created_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS simulation_runs (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    scenario_name TEXT NOT NULL,
    seed BIGINT NOT NULL,
    request_json JSONB NOT NULL,
    result_json JSONB NOT NULL,
    created_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS event_outbox (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL,
    category TEXT NOT NULL,
    envelope_json JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'published', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_event_outbox_pending ON event_outbox(created_at ASC) WHERE status = 'pending';

CREATE TABLE IF NOT EXISTS ai_documents (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID,
    title TEXT NOT NULL,
    storage_path TEXT,
    created_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS ai_document_chunks (
    id UUID PRIMARY KEY,
    document_id UUID NOT NULL REFERENCES ai_documents(id) ON DELETE CASCADE,
    organization_id UUID NOT NULL,
    chunk_index INTEGER NOT NULL,
    content TEXT NOT NULL,
    embedding vector(768),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_ai_chunks_org ON ai_document_chunks(organization_id);

-- -----------------------------------------------------------------------------
-- Row-Level Security (RLS) Defense-in-Depth for Multi-Tenant Isolation
-- Rust API sets `SET LOCAL app.current_org_id = '<uuid>'` inside transactions.
-- -----------------------------------------------------------------------------
DO $$
DECLARE
    tbl TEXT;
BEGIN
    FOR tbl IN SELECT unnest(ARRAY[
        'warehouses', 'warehouse_access', 'warehouse_layouts', 'spatial_objects',
        'storage_locations', 'categories', 'suppliers', 'products',
        'inventory_batches', 'stock_movements', 'stock_reservations',
        'audit_logs', 'retrieval_tasks', 'alerts', 'optimization_runs',
        'simulation_runs', 'event_outbox', 'ai_documents', 'ai_document_chunks'
    ])
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY;', tbl);
        EXECUTE format(
            'DROP POLICY IF EXISTS tenant_isolation_%I ON %I;',
            tbl, tbl
        );
        EXECUTE format(
            'CREATE POLICY tenant_isolation_%I ON %I USING (app.current_org_id() IS NULL OR organization_id = app.current_org_id()) WITH CHECK (app.current_org_id() IS NULL OR organization_id = app.current_org_id());',
            tbl, tbl
        );
    END LOOP;
END $$;
