-- =============================================================================
-- Seed 0001: Reproducible Academic Demo & Benchmark Organization + Warehouse
-- =============================================================================
-- Safe idempotent seed for local testing & capstone demo.

INSERT INTO "user" (id, name, email, "emailVerified")
VALUES
    ('usr_owner_demo', 'Aarav Mehta (Owner)', 'owner@stockmind.local', TRUE),
    ('usr_mgr_demo', 'Priya Sharma (Manager)', 'manager@stockmind.local', TRUE),
    ('usr_sup_demo', 'Rohan Verma (Supervisor)', 'supervisor@stockmind.local', TRUE),
    ('usr_wrk_demo', 'Kavya Nair (Worker)', 'worker@stockmind.local', TRUE)
ON CONFLICT (id) DO NOTHING;

INSERT INTO "organization" (id, name, slug)
VALUES ('01950f40-0000-7000-8000-000000000001', 'StockMind Demo Logistics', 'stockmind-demo')
ON CONFLICT (id) DO NOTHING;

INSERT INTO "member" (id, "organizationId", "userId", role)
VALUES
    ('mem_01', '01950f40-0000-7000-8000-000000000001', 'usr_owner_demo', 'owner'),
    ('mem_02', '01950f40-0000-7000-8000-000000000001', 'usr_mgr_demo', 'warehouse_manager'),
    ('mem_03', '01950f40-0000-7000-8000-000000000001', 'usr_sup_demo', 'supervisor'),
    ('mem_04', '01950f40-0000-7000-8000-000000000001', 'usr_wrk_demo', 'worker')
ON CONFLICT (id) DO NOTHING;

INSERT INTO warehouses (id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count)
VALUES (
    '01950f40-1000-7000-8000-000000000001',
    '01950f40-0000-7000-8000-000000000001',
    'WH-BLR-01',
    'Bengaluru Cold-Chain Hub',
    'Electronic City Phase 2, Bengaluru',
    'Asia/Kolkata',
    40.0, 10.0, 30.0, 1
)
ON CONFLICT (id) DO NOTHING;

INSERT INTO warehouse_access (organization_id, warehouse_id, user_id, granted_by)
VALUES
    ('01950f40-0000-7000-8000-000000000001', '01950f40-1000-7000-8000-000000000001', 'usr_mgr_demo', 'usr_owner_demo'),
    ('01950f40-0000-7000-8000-000000000001', '01950f40-1000-7000-8000-000000000001', 'usr_sup_demo', 'usr_owner_demo'),
    ('01950f40-0000-7000-8000-000000000001', '01950f40-1000-7000-8000-000000000001', 'usr_wrk_demo', 'usr_owner_demo')
ON CONFLICT (warehouse_id, user_id) DO NOTHING;

INSERT INTO categories (id, organization_id, name, description)
VALUES
    ('01950f40-a000-7000-8000-000000000001', '01950f40-0000-7000-8000-000000000001', 'Biologics & Cold Chain', 'Temperature-controlled medical biologics'),
    ('01950f40-a000-7000-8000-000000000002', '01950f40-0000-7000-8000-000000000001', 'Dry Consumables', 'Ambient medical and surgical supplies')
ON CONFLICT (id) DO NOTHING;

INSERT INTO suppliers (id, organization_id, name, contact_email, phone)
VALUES
    ('01950f40-b000-7000-8000-000000000001', '01950f40-0000-7000-8000-000000000001', 'MedCore BioLabs', 'supply@medcore.example', '+91-80-40001000')
ON CONFLICT (id) DO NOTHING;
