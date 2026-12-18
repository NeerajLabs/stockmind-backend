# API Contract Changelog

All notable changes to `/api/v1/` OpenAPI contracts (`contracts/openapi.yaml`, `contracts/openapi.json`) and WebSocket event schemas (`contracts/events.schema.json`) are recorded here.

## [1.0.0] - 2026-12-11
### Added
- Initial OpenAPI 3.1.0 contract under `/api/v1/` covering:
  - Health & readiness (`/health`, `/ready`)
  - Organization, department/team, member, role, and warehouse-access management
  - Inventory management (products, categories, suppliers, batches, stock adjustments, transfers, reservations, movements, CSV import/export, reports, audit logs)
  - Spatial management (warehouses, floors, layout versions, 3D objects, storage locations, layout validation, duplication, Three.js-compatible export/import)
  - Route planning (BFS, Dijkstra, A*, single & multi-item retrieval, optional execution traces)
  - Placement optimization (deterministic heuristic & genetic algorithm, confirmation apply)
  - Expiry monitoring & alerts (FEFO recommendations, alert acknowledgement/resolution, scheduled check trigger)
  - Retrieval task lifecycle (assign, accept, progress, complete, cancel, review, worker position updates)
  - Simulation scenarios & algorithm benchmarking
  - AI-assisted inventory intelligence & RAG document indexing
  - Real-time WebSocket ticket issuance (`POST /api/v1/warehouses/{warehouse_id}/realtime-token`)
- Initial `contracts/events.schema.json` (v1.0.0) for the 11 WebSocket & outbox event categories.
