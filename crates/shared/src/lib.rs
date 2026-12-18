pub mod auth;
pub mod coords;
pub mod error;
pub mod events;
pub mod pagination;

pub use auth::{AuthContext, Permission, Role};
pub use coords::{Dimensions3D, GridCoord, Point3D, Rotation3D};
pub use error::{ApiError, ProblemDetails};
pub use events::{EventCategory, EventEnvelope};
pub use pagination::{PaginatedResponse, PaginationParams};
