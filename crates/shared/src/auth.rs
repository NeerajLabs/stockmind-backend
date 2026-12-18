use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// Five canonical organization roles supported across Better Auth and Rust API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    WarehouseManager,
    Supervisor,
    Worker,
}

impl Role {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "owner" | "organization_owner" => Some(Self::Owner),
            "admin" | "administrator" => Some(Self::Admin),
            "warehouse_manager" | "manager" => Some(Self::WarehouseManager),
            "supervisor" => Some(Self::Supervisor),
            "worker" | "member" => Some(Self::Worker),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::WarehouseManager => "warehouse_manager",
            Self::Supervisor => "supervisor",
            Self::Worker => "worker",
        }
    }

    /// Returns whether this role grants org-wide access across all warehouses without explicit warehouse_access rows.
    pub fn has_org_wide_warehouse_access(&self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Server-side authoritative permission check.
    pub fn has_permission(&self, perm: Permission) -> bool {
        match self {
            Self::Owner => true,
            Self::Admin => !matches!(perm, Permission::OrganizationDelete),
            Self::WarehouseManager => matches!(
                perm,
                Permission::WarehouseRead
                    | Permission::WarehouseWrite
                    | Permission::LayoutRead
                    | Permission::LayoutWrite
                    | Permission::InventoryRead
                    | Permission::InventoryWrite
                    | Permission::InventoryTransfer
                    | Permission::InventoryImportExport
                    | Permission::TaskRead
                    | Permission::TaskAssign
                    | Permission::TaskExecute
                    | Permission::TaskReview
                    | Permission::AlertRead
                    | Permission::AlertManage
                    | Permission::PathfindingRun
                    | Permission::OptimizationRun
                    | Permission::OptimizationApply
                    | Permission::SimulationRun
                    | Permission::AiQuery
                    | Permission::AiDocumentManage
                    | Permission::AuditRead
                    | Permission::RealtimeConnect
            ),
            Self::Supervisor => matches!(
                perm,
                Permission::WarehouseRead
                    | Permission::LayoutRead
                    | Permission::InventoryRead
                    | Permission::InventoryWrite
                    | Permission::InventoryTransfer
                    | Permission::TaskRead
                    | Permission::TaskAssign
                    | Permission::TaskExecute
                    | Permission::TaskReview
                    | Permission::AlertRead
                    | Permission::AlertManage
                    | Permission::PathfindingRun
                    | Permission::OptimizationRun
                    | Permission::SimulationRun
                    | Permission::AiQuery
                    | Permission::RealtimeConnect
            ),
            Self::Worker => matches!(
                perm,
                Permission::WarehouseRead
                    | Permission::LayoutRead
                    | Permission::InventoryRead
                    | Permission::TaskRead
                    | Permission::TaskExecute
                    | Permission::AlertRead
                    | Permission::PathfindingRun
                    | Permission::AiQuery
                    | Permission::RealtimeConnect
            ),
        }
    }
}

/// Fine-grained server-side permissions enforced on every protected API endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    OrganizationManage,
    OrganizationDelete,
    MemberManage,
    WarehouseRead,
    WarehouseWrite,
    LayoutRead,
    LayoutWrite,
    InventoryRead,
    InventoryWrite,
    InventoryTransfer,
    InventoryImportExport,
    TaskRead,
    TaskAssign,
    TaskExecute,
    TaskReview,
    AlertRead,
    AlertManage,
    PathfindingRun,
    OptimizationRun,
    OptimizationApply,
    SimulationRun,
    AiQuery,
    AiDocumentManage,
    AuditRead,
    RealtimeConnect,
}

/// Verified server-side authentication & tenant context (never constructed from unverified client headers).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthContext {
    pub user_id: String,
    pub email: Option<String>,
    pub session_id: Option<String>,
    pub organization_id: Uuid,
    pub role: Role,
    /// If non-empty, restricts non-org-wide roles to these specific warehouses.
    pub allowed_warehouse_ids: Vec<Uuid>,
    pub request_id: String,
}

impl AuthContext {
    pub fn has_permission(&self, perm: Permission) -> bool {
        self.role.has_permission(perm)
    }

    pub fn can_access_warehouse(&self, warehouse_id: Uuid) -> bool {
        if self.role.has_org_wide_warehouse_access() {
            return true;
        }
        self.allowed_warehouse_ids.contains(&warehouse_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rbac_matrix_enforces_least_privilege() {
        assert!(Role::Owner.has_permission(Permission::OrganizationDelete));
        assert!(!Role::Admin.has_permission(Permission::OrganizationDelete));
        assert!(Role::Admin.has_permission(Permission::MemberManage));
        assert!(Role::WarehouseManager.has_permission(Permission::OptimizationApply));
        assert!(!Role::Supervisor.has_permission(Permission::OptimizationApply));
        assert!(!Role::Supervisor.has_permission(Permission::LayoutWrite));
        assert!(Role::Supervisor.has_permission(Permission::TaskAssign));
        assert!(Role::Worker.has_permission(Permission::TaskExecute));
        assert!(!Role::Worker.has_permission(Permission::TaskAssign));
        assert!(!Role::Worker.has_permission(Permission::InventoryWrite));
    }
}
