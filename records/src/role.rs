use serde::{Deserialize, Serialize};

/// What a person can do in one lab. An administrator can do everything in all
/// labs, which is a property of the person and not of a lab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    LabManager,
    Member,
}

impl Role {
    pub const ALL: [Role; 2] = [Role::LabManager, Role::Member];

    /// The name the role is stored under.
    pub fn key(self) -> &'static str {
        match self {
            Role::LabManager => "lab_manager",
            Role::Member => "member",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::LabManager => "Lab manager",
            Role::Member => "Member",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.key() == key)
    }

    /// Whether the role may add and change the lab's devices.
    pub fn manages_devices(self) -> bool {
        self == Role::LabManager
    }
}
