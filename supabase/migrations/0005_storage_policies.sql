-- =============================================================================
-- Migration 0005: Supabase Storage Buckets & Tenant Policies
-- =============================================================================
-- Note: In Supabase PostgreSQL, storage.buckets and storage.objects exist.
-- This block is guarded so local vanilla Postgres + pgvector skips gracefully if storage schema is absent.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.schemata WHERE schema_name = 'storage') THEN
        INSERT INTO storage.buckets (id, name, public, file_size_limit, allowed_mime_types)
        VALUES (
            'warehouse-documents',
            'warehouse-documents',
            FALSE,
            10485760,
            ARRAY['application/pdf', 'text/plain', 'text/markdown', 'text/csv', 'application/json', 'image/png', 'image/jpeg']
        )
        ON CONFLICT (id) DO NOTHING;
    END IF;
END $$;
