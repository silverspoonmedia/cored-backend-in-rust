//! `Support\InvoiceChannelAuthorizer`: decide whether a user may subscribe to an invoice's
//! buyer-facing payment screen, mirroring `ServicePurchasePolicy`.

use laravel::db::{self, FromRow};

use core_platform::identity::rbac_database::DatabaseRbac;
use core_platform::identity::role::RoleService;

use crate::payment_gateway::model::Invoice;

/// `canSubscribe($user, $invoice)`: staff with `view invoice`, or the invoiceable's owner.
pub async fn can_subscribe(user_id: &str, invoice: &Invoice) -> bool {
    if RoleService::new(DatabaseRbac)
        .can(user_id, "view invoice")
        .await
        .unwrap_or(false)
    {
        return true;
    }

    if matches!(
        invoice.invoiceable_type.as_str(),
        "service_purchase"
            | "App\\Domain\\Service\\Models\\ServicePurchase"
            | "service_addon_renewal"
            | "App\\Domain\\Service\\Models\\ServiceAddonRenewal"
    ) {
        return owner_matches(invoice, user_id).await;
    }

    if invoice.is_for_subscription() {
        return subscription_email_matches(invoice, user_id).await;
    }

    false
}

async fn owner_matches(invoice: &Invoice, user_id: &str) -> bool {
    let table = if invoice.invoiceable_type.contains("AddonRenewal")
        || invoice.invoiceable_type == "service_addon_renewal"
    {
        "service_addon_renewals"
    } else {
        "service_purchases"
    };

    #[derive(FromRow)]
    struct Owner {
        user_id: Option<String>,
    }

    let row: Option<Owner> = db::table(table)
        .select(["user_id"])
        .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
        .first()
        .await
        .ok()
        .flatten();

    row.and_then(|row| row.user_id)
        .is_some_and(|owner| owner == user_id)
}

async fn subscription_email_matches(invoice: &Invoice, user_id: &str) -> bool {
    #[derive(FromRow)]
    struct Subscriber {
        subscriber_email: Option<String>,
    }

    let subscriber: Option<Subscriber> = db::table("subscriptions")
        .select(["subscriber_email"])
        .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
        .first()
        .await
        .ok()
        .flatten();
    let Some(email) = subscriber.and_then(|row| row.subscriber_email) else {
        return false;
    };
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return false;
    }

    #[derive(FromRow)]
    struct UserEmail {
        email: Option<String>,
    }

    let user: Option<UserEmail> = db::table("users")
        .select(["email"])
        .filter(db::col("id").eq(user_id))
        .first()
        .await
        .ok()
        .flatten();
    let Some(user_email) = user.and_then(|row| row.email) else {
        return false;
    };

    user_email.trim().to_lowercase() == email
}
