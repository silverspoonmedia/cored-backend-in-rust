//! `App\Domain\Notification\Notifications\NotificationType`: the catalogue of activity types.
//!
//! Each value is the stored `activity_notifications.type`, the suffix of its localized
//! message key (`api/notifications.types.{type}`), its Bootstrap icon, and — before an admin
//! saves an audience — the roles it broadcasts to. A type that is not in this list is an
//! unknown type on the wire, never a silent drop.

use serde::{Deserialize, Serialize};

/// The seven activity types the application emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationType {
    UserCreated,
    UserUpdated,
    UserDeleted,
    AccountUpdated,
    ServiceSubscriptionGrace,
    ServiceSubscriptionExpired,
    InferenceUnregisteredModel,
}

impl NotificationType {
    /// Every case, in the enum's declaration order — the order `listPresented()` presents.
    pub const ALL: [Self; 7] = [
        Self::UserCreated,
        Self::UserUpdated,
        Self::UserDeleted,
        Self::AccountUpdated,
        Self::ServiceSubscriptionGrace,
        Self::ServiceSubscriptionExpired,
        Self::InferenceUnregisteredModel,
    ];

    /// The stored value, which is also the enum's `tryFrom` key.
    pub fn value(self) -> &'static str {
        match self {
            Self::UserCreated => "user_created",
            Self::UserUpdated => "user_updated",
            Self::UserDeleted => "user_deleted",
            Self::AccountUpdated => "account_updated",
            Self::ServiceSubscriptionGrace => "service_subscription_grace",
            Self::ServiceSubscriptionExpired => "service_subscription_expired",
            Self::InferenceUnregisteredModel => "inference_unregistered_model",
        }
    }

    /// `NotificationType::tryFrom($value)`.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|case| case.value() == value)
    }

    /// `icon()`: the Bootstrap class the bell renders.
    pub fn icon(self) -> &'static str {
        match self {
            Self::UserCreated => "bi bi-person-plus",
            Self::UserUpdated => "bi bi-person-gear",
            Self::UserDeleted => "bi bi-person-x",
            Self::AccountUpdated => "bi bi-person-gear",
            Self::ServiceSubscriptionGrace => "bi bi-hourglass-split",
            Self::ServiceSubscriptionExpired => "bi bi-exclamation-triangle",
            Self::InferenceUnregisteredModel => "bi bi-cpu",
        }
    }

    /// `defaultRoles()`: the audience before any setting row exists.
    pub fn default_roles(self) -> &'static [&'static str] {
        match self {
            Self::UserCreated | Self::UserUpdated | Self::UserDeleted => &["Root", "Admin"],
            Self::InferenceUnregisteredModel => &["Root", "Admin", "Management"],
            Self::AccountUpdated | Self::ServiceSubscriptionGrace | Self::ServiceSubscriptionExpired => &[],
        }
    }

    /// `messageKey()`.
    pub fn message_key(self) -> String {
        format!("api/notifications.types.{}", self.value())
    }

    /// `tableId()`: the DataTable a client reloads, or `None` for a personal note.
    pub fn table_id(self) -> Option<&'static str> {
        match self {
            Self::UserCreated | Self::UserUpdated | Self::UserDeleted => Some("users-table"),
            Self::InferenceUnregisteredModel => Some("inference-model-cards-table"),
            Self::AccountUpdated | Self::ServiceSubscriptionGrace | Self::ServiceSubscriptionExpired => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_round_trips_through_parse() {
        for case in NotificationType::ALL {
            assert_eq!(NotificationType::parse(case.value()), Some(case));
        }
    }

    #[test]
    fn an_unknown_value_is_not_a_type() {
        assert_eq!(NotificationType::parse("nope"), None);
    }

    #[test]
    fn the_audience_defaults_match_the_oracle() {
        assert_eq!(NotificationType::UserCreated.default_roles(), &["Root", "Admin"]);
        assert_eq!(
            NotificationType::InferenceUnregisteredModel.default_roles(),
            &["Root", "Admin", "Management"]
        );
        assert!(NotificationType::AccountUpdated.default_roles().is_empty());
    }

    #[test]
    fn only_list_change_types_name_a_table() {
        assert_eq!(NotificationType::UserUpdated.table_id(), Some("users-table"));
        assert_eq!(NotificationType::AccountUpdated.table_id(), None);
    }
}
