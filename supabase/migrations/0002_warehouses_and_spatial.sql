-- =============================================================================
-- Migration 0002: Warehouses, Access Control, Spatial Layouts & Locations
-- =============================================================================

CREATE TABLE IF NOT EXISTS warehouses (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    address TEXT,
    timezone TEXT NOT NULL DEFAULT 'UTC',
    width_m DOUBLE PRECISION NOT NULL CHECK (width_m > 0),
    height_m DOUBLE PRECISION NOT NULL CHECK (height_m > 0),
    depth_m DOUBLE PRECISION NOT NULL CHECK (depth_m > 0),
    floors_count INTEGER NOT NULL DEFAULT 1 CHECK (floors_count >= 1),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, code)
);
CREATE INDEX IF NOT EXISTS idx_warehouses_org ON warehouses(organization_id);

CREATE TABLE IF NOT EXISTS warehouse_access (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
    granted_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (warehouse_id, user_id)
);
CREATE INDEX IF NOT EXISTS idx_warehouse_access_user ON warehouse_access(organization_id, user_id);

CREATE TABLE IF NOT EXISTS warehouse_layouts (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK (version >= 1),
    name TEXT NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT FALSE,
    cell_size_m DOUBLE PRECISION NOT NULL DEFAULT 1.0 CHECK (cell_size_m >= 0.25),
    validation_json JSONB NOT NULL DEFAULT '{"valid":true,"errors":[],"warnings":[]}'::jsonb,
    created_by TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (warehouse_id, version)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_warehouse_layouts_single_active
    ON warehouse_layouts(warehouse_id) WHERE is_active = TRUE;

CREATE TABLE IF NOT EXISTS spatial_objects (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    layout_id UUID NOT NULL REFERENCES warehouse_layouts(id) ON DELETE CASCADE,
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    object_type TEXT NOT NULL CHECK (
        object_type IN (
            'zone', 'aisle', 'rack', 'shelf', 'bin',
            'entrance', 'exit', 'loading_area', 'restricted_area',
            'walkable_space', 'obstacle'
        )
    ),
    floor INTEGER NOT NULL DEFAULT 0 CHECK (floor >= 0),
    parent_id UUID,
    pos_x DOUBLE PRECISION NOT NULL,
    pos_y DOUBLE PRECISION NOT NULL,
    pos_z DOUBLE PRECISION NOT NULL,
    width_m DOUBLE PRECISION NOT NULL CHECK (width_m > 0),
    height_m DOUBLE PRECISION NOT NULL CHECK (height_m > 0),
    depth_m DOUBLE PRECISION NOT NULL CHECK (depth_m > 0),
    rot_x DOUBLE PRECISION NOT NULL DEFAULT 0,
    rot_y DOUBLE PRECISION NOT NULL DEFAULT 0,
    rot_z DOUBLE PRECISION NOT NULL DEFAULT 0,
    walkable BOOLEAN NOT NULL DEFAULT FALSE,
    restricted BOOLEAN NOT NULL DEFAULT FALSE,
    max_weight_kg DOUBLE PRECISION,
    max_volume_m3 DOUBLE PRECISION,
    shelves_count INTEGER,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    UNIQUE (layout_id, code)
);
CREATE INDEX IF NOT EXISTS idx_spatial_objects_layout ON spatial_objects(layout_id);

CREATE TABLE IF NOT EXISTS storage_locations (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    warehouse_id UUID NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    layout_id UUID NOT NULL REFERENCES warehouse_layouts(id) ON DELETE CASCADE,
    rack_object_id UUID REFERENCES spatial_objects(id) ON DELETE SET NULL,
    code TEXT NOT NULL,
    floor INTEGER NOT NULL DEFAULT 0,
    shelf_level INTEGER NOT NULL DEFAULT 1,
    bin_index INTEGER NOT NULL DEFAULT 1,
    pos_x DOUBLE PRECISION NOT NULL,
    pos_y DOUBLE PRECISION NOT NULL,
    pos_z DOUBLE PRECISION NOT NULL,
    width_m DOUBLE PRECISION NOT NULL CHECK (width_m > 0),
    height_m DOUBLE PRECISION NOT NULL CHECK (height_m > 0),
    depth_m DOUBLE PRECISION NOT NULL CHECK (depth_m > 0),
    access_x DOUBLE PRECISION NOT NULL,
    access_y DOUBLE PRECISION NOT NULL,
    access_z DOUBLE PRECISION NOT NULL,
    capacity_units INTEGER NOT NULL CHECK (capacity_units > 0),
    occupied_units INTEGER NOT NULL DEFAULT 0 CHECK (occupied_units >= 0),
    max_weight_kg DOUBLE PRECISION,
    is_restricted BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (layout_id, code)
);
CREATE INDEX IF NOT EXISTS idx_storage_locations_warehouse ON storage_locations(warehouse_id);
