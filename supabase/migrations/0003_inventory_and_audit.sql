-- =============================================================================
-- Migration 0003: Inventory Engine, Transactions, Reservations & Audit Logs
-- =============================================================================

CREATE TABLE IF NOT EXISTS categories (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, name)
);

CREATE TABLE IF NOT EXISTS suppliers (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    name TEXT NOT NULL,
    contact_email TEXT,
    phone TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, name)
);

CREATE TABLE IF NOT EXISTS products (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    sku TEXT NOT NULL,
    barcode TEXT,
    name TEXT NOT NULL,
    category_id UUID REFERENCES categories(id) ON DELETE SET NULL,
    supplier_id UUID REFERENCES suppliers(id) ON DELETE SET NULL,
    low_stock_threshold INTEGER NOT NULL DEFAULT 10 CHECK (low_stock_threshold >= 0),
    expiry_warning_days INTEGER NOT NULL DEFAULT 14 CHECK (expiry_warning_days >= 1),
    weight_kg DOUBLE PRECISION NOT NULL DEFAULT 1.0 CHECK (weight_kg >= 0),
    volume_m3 DOUBLE PRECISION NOT NULL DEFAULT 0.05 CHECK (volume_m3 >= 0),
    retrieval_frequency DOUBLE PRECISION NOT NULL DEFAULT 1.0 CHECK (retrieval_frequency >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, sku)
);
CREATE INDEX IF NOT EXISTS idx_products_org_name ON products(organization_id, name);
CREATE INDEX IF NOT EXISTS idx_products_barcode ON products(organization_id, barcode) WHERE barcode IS NOT NULL;

CREATE TABLE IF NOT EXISTS inventory_batches (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    location_id UUID REFERENCES storage_locations(id) ON DELETE SET NULL,
    batch_number TEXT NOT NULL,
    manufacturing_date DATE,
    expiry_date DATE,
    available_qty INTEGER NOT NULL DEFAULT 0 CHECK (available_qty >= 0),
    reserved_qty INTEGER NOT NULL DEFAULT 0 CHECK (reserved_qty >= 0),
    damaged_qty INTEGER NOT NULL DEFAULT 0 CHECK (damaged_qty >= 0),
    expired_qty INTEGER NOT NULL DEFAULT 0 CHECK (expired_qty >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, warehouse_id, product_id, batch_number)
);
CREATE INDEX IF NOT EXISTS idx_batches_expiry ON inventory_batches(warehouse_id, expiry_date) WHERE available_qty > 0;
CREATE INDEX IF NOT EXISTS idx_batches_product ON inventory_batches(warehouse_id, product_id);

CREATE TABLE IF NOT EXISTS stock_movements (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    batch_id UUID NOT NULL REFERENCES inventory_batches(id) ON DELETE CASCADE,
    movement_type TEXT NOT NULL CHECK (
        movement_type IN ('receive', 'restock', 'pick', 'damage', 'expire', 'correction', 'transfer_out', 'transfer_in', 'reserve', 'release')
    ),
    quantity_delta INTEGER NOT NULL,
    from_location_id UUID,
    to_location_id UUID,
    reason TEXT,
    actor_user_id TEXT NOT NULL,
    idempotency_key UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_movements_warehouse_time ON stock_movements(warehouse_id, created_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_movements_idempotency
    ON stock_movements(organization_id, warehouse_id, idempotency_key) WHERE idempotency_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS stock_reservations (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    batch_id UUID NOT NULL REFERENCES inventory_batches(id) ON DELETE CASCADE,
    task_id UUID,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'consumed', 'released')),
    created_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_reservations_batch_active ON stock_reservations(batch_id) WHERE status = 'active';

CREATE TABLE IF NOT EXISTS idempotency_keys (
    organization_id UUID NOT NULL,
    scope TEXT NOT NULL,
    idempotency_key UUID NOT NULL,
    response_status INTEGER NOT NULL,
    response_body JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (organization_id, scope, idempotency_key)
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    actor_user_id TEXT NOT NULL,
    operation TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    before_value JSONB,
    after_value JSONB,
    request_id TEXT,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_audit_logs_org_time ON audit_logs(organization_id, occurred_at DESC);
