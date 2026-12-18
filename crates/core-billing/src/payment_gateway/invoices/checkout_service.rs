//! `Services\Payment\{InvoiceChannelCheckoutService,InvoiceActiveCheckoutCancellationService,
//! InvoiceCustomerDetailsResolver,PaymentChannelRouteSnapshotService}` and the charge half of
//! `InvoiceChannelFeeService`.

use laravel::db::{self, FromRow};
use serde_json::{Map, Value};

use core_platform::localization;
use core_platform::settings::{CachedSettingsStore, DatabaseSettingsTable, SettingsReader};

use crate::payment_gateway::channels::resolver::{self, Resolver};
use crate::payment_gateway::channels::GatewayCredentials;
use crate::payment_gateway::invoices::session;
use crate::payment_gateway::model::{
    self, Invoice, PaymentChannel, PaymentChannelRoute, PaymentGateway,
};
use crate::payment_gateway::routing::{PaymentChannelFeeCalculator, RouteFee, RoutingPolicy};

pub enum CheckoutOutcome {
    Success {
        data: Value,
        http: u16,
        message_key: &'static str,
    },
    Failure {
        message: String,
        http: u16,
        snap_fallback_available: bool,
        failed_routes: u32,
        failed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutInput {
    pub channel_code: String,
    pub quantity: Option<i64>,
    pub buyer: Option<Buyer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buyer {
    pub name: String,
    pub email: String,
    pub phone: String,
}

pub async fn checkout(
    invoice: &Invoice,
    input: &CheckoutInput,
    actor_id: Option<&str>,
    policy: &RoutingPolicy,
    credentials: &GatewayCredentials,
    locale: &str,
) -> laravel::Result<CheckoutOutcome> {
    if let Some(quantity) = input.quantity {
        if let Some(failure) = apply_service_purchase_quantity(invoice, quantity, locale).await? {
            return Ok(CheckoutOutcome::Failure {
                message: failure.message,
                http: failure.http,
                snap_fallback_available: false,
                failed_routes: 0,
                failed: true,
            });
        }
    }

    let invoice = if input.quantity.is_some() {
        model::invoice(&invoice.id)
            .await?
            .ok_or_else(crate::service::ledger::data_not_found)?
    } else {
        invoice.clone()
    };
    let mut invoice = abandon_active_checkout(&invoice).await?;

    let channel = match model::channel_by_code(&input.channel_code).await? {
        Some(channel) if channel.is_active => channel,
        _ => return not_available(locale),
    };

    let routes = resolver::hydrate(model::routes_for_channel(&channel.id).await?).await?;
    let viable = Resolver { policy, credentials }.viable_routes(&channel, &routes);
    if viable.is_empty() {
        return not_available(locale);
    }

    let mut last_message = localization::get(locale, "api/payments.channels.checkout_failed");
    let mut failed_routes = 0u32;

    for route_row in viable {
        let Some(gateway) = route_row.gateway.clone() else {
            failed_routes += 1;
            continue;
        };

        let Some(updated) = assign_gateway_for_route(&invoice, &gateway).await? else {
            return Ok(CheckoutOutcome::Failure {
                message: localization::get(locale, "api/payments.channels.checkout_failed"),
                http: 422,
                snap_fallback_available: false,
                failed_routes,
                failed: true,
            });
        };
        invoice = updated;

        if gateway.name == "midtrans" {
            invoice = apply_before_charge(&invoice, &channel.code, &route_row.route).await?;
        }

        let charge = match gateway.name.as_str() {
            "midtrans" => {
                let params = midtrans_charge_params(&route_row.route);
                charge_midtrans(&invoice, params, locale).await
            }
            "ipaymu" => {
                charge_ipaymu(&invoice, &route_row.route, input.buyer.as_ref(), actor_id, locale).await
            }
            _ => Err(localization::get(locale, "api/payments.channels.unsupported_gateway")),
        };

        let data = match charge {
            Ok(data) => data,
            Err(message) => {
                last_message = message;
                failed_routes += 1;
                continue;
            }
        };

        invoice = persist_successful_checkout(&invoice, &gateway, &channel, &route_row.route).await?;
        let snapshot = match invoice.payment_channel_route_snapshot_id.as_deref() {
            Some(id) => model::snapshot(id).await?,
            None => None,
        };
        let normalized = session::normalize(
            &channel,
            &gateway,
            &invoice,
            &data,
            snapshot.as_ref(),
            locale,
        );

        return Ok(CheckoutOutcome::Success {
            data: normalized,
            http: 201,
            message_key: "api/payments.channels.checkout_created",
        });
    }

    Ok(CheckoutOutcome::Failure {
        message: last_message,
        http: 422,
        snap_fallback_available: true,
        failed_routes,
        failed: true,
    })
}

fn not_available(locale: &str) -> laravel::Result<CheckoutOutcome> {
    Ok(CheckoutOutcome::Failure {
        message: localization::get(locale, "api/payments.channels.not_available"),
        http: 422,
        snap_fallback_available: true,
        failed_routes: 0,
        failed: false,
    })
}

/// `InvoiceActiveCheckoutCancellationService::abandonActiveCheckout()`.
pub async fn abandon_active_checkout(invoice: &Invoice) -> laravel::Result<Invoice> {
    let has_session = invoice
        .external_transaction_id
        .as_deref()
        .is_some_and(|tid| !tid.is_empty())
        || invoice
            .payment_channel_code
            .as_deref()
            .is_some_and(|code| !code.is_empty())
        || has_gateway_response_payload(&invoice.id).await?;

    if !has_session {
        return Ok(invoice.clone());
    }

    reset_checkout_fields(&invoice.id).await?;
    model::invoice(&invoice.id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)
}

/// `InvoiceChannelFeeService::resetForFreshCheckout()`.
pub async fn reset_checkout_fields(invoice_id: &str) -> laravel::Result<()> {
    let subtotal = (invoice_subtotal(invoice_id).await? * 100.0).round() / 100.0;
    db::table("invoices")
        .filter(db::col("id").eq(invoice_id))
        .update(db::values! {
            external_transaction_id: Option::<String>::None,
            payment_channel_code: Option::<String>::None,
            gateway_request_payload: Option::<String>::None,
            gateway_response_payload: Option::<String>::None,
            payment_gateway_id: Option::<String>::None,
            payment_channel_fee: 0.0,
            customer_gross_total: subtotal,
            payment_channel_route_id: Option::<String>::None,
            payment_channel_route_snapshot_id: Option::<String>::None,
            updated_at: core_platform::support::instant(),
        })
        .await
        .map(|_| ())
}

async fn invoice_subtotal(invoice_id: &str) -> laravel::Result<f64> {
    #[derive(FromRow)]
    struct Amount {
        subtotal: laravel::numeric::Decimal,
    }
    let row: Option<Amount> = db::table("invoices")
        .select(["subtotal"])
        .filter(db::col("id").eq(invoice_id))
        .first()
        .await?;
    Ok(row.and_then(|row| row.subtotal.to_f64()).unwrap_or(0.0))
}

async fn has_gateway_response_payload(invoice_id: &str) -> laravel::Result<bool> {
    #[derive(FromRow)]
    struct Payload {
        gateway_response_payload: Option<String>,
    }
    let row: Option<Payload> = db::table("invoices")
        .select(["gateway_response_payload"])
        .filter(db::col("id").eq(invoice_id))
        .first()
        .await?;
    Ok(row.and_then(|row| row.gateway_response_payload).is_some_and(|payload| {
        let trimmed = payload.trim();
        !trimmed.is_empty() && !matches!(trimmed, "[]" | "{}" | "null")
    }))
}

async fn assign_gateway_for_route(
    invoice: &Invoice,
    gateway: &PaymentGateway,
) -> laravel::Result<Option<Invoice>> {
    let current = model::invoice(&invoice.id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)?;
    if current.status != "pending" && current.status != "challenge" {
        return Ok(None);
    }

    db::table("invoices")
        .filter(db::col("id").eq(invoice.id.as_str()))
        .update(db::values! {
            payment_gateway_id: gateway.id.as_str(),
            updated_at: core_platform::support::instant(),
        })
        .await?;

    model::invoice(&invoice.id).await
}

async fn apply_before_charge(
    invoice: &Invoice,
    channel_code: &str,
    route: &PaymentChannelRoute,
) -> laravel::Result<Invoice> {
    if setting_config_string("payment.channel_fee_bearer", "buyer".to_owned()).await != "buyer" {
        return Ok(invoice.clone());
    }

    let snapshot = match invoice.payment_channel_route_snapshot_id.as_deref() {
        Some(existing_id) => match model::snapshot(existing_id).await? {
            Some(existing) => existing,
            None => model::capture_snapshot(route, channel_code).await?,
        },
        None => model::capture_snapshot(route, channel_code).await?,
    };
    let currency = if invoice.currency.is_empty() {
        "IDR"
    } else {
        invoice.currency.as_str()
    };
    let subtotal = invoice.subtotal;
    let fee = PaymentChannelFeeCalculator::estimate(
        RouteFee {
            fee_flat: snapshot.fee_flat,
            fee_percent: snapshot.fee_percent,
        },
        subtotal,
        currency,
    );

    db::table("invoices")
        .filter(db::col("id").eq(invoice.id.as_str()))
        .update(db::values! {
            payment_channel_fee: fee,
            customer_gross_total: subtotal + fee,
            payment_channel_route_snapshot_id: snapshot.id.as_str(),
            updated_at: core_platform::support::instant(),
        })
        .await?;

    model::invoice(&invoice.id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)
}

async fn persist_successful_checkout(
    invoice: &Invoice,
    gateway: &PaymentGateway,
    channel: &PaymentChannel,
    route: &PaymentChannelRoute,
) -> laravel::Result<Invoice> {
    let current = model::invoice(&invoice.id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)?;
    let snapshot_id = match current.payment_channel_route_snapshot_id.clone() {
        Some(id) if model::snapshot(&id).await?.is_some() => id,
        _ => model::capture_snapshot(route, &channel.code).await?.id,
    };

    db::table("invoices")
        .filter(db::col("id").eq(invoice.id.as_str()))
        .update(db::values! {
            payment_gateway_id: gateway.id.as_str(),
            payment_channel_code: channel.code.as_str(),
            payment_channel_route_id: route.id.as_str(),
            payment_channel_route_snapshot_id: snapshot_id.as_str(),
            updated_at: core_platform::support::instant(),
        })
        .await?;

    model::invoice(&invoice.id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)
}

fn midtrans_charge_params(route: &PaymentChannelRoute) -> Value {
    let payment_type = route.provider_payment_type.clone();
    let channel = route.provider_payment_channel.clone().unwrap_or_default();
    let mut object = Map::new();
    object.insert("payment_type".to_owned(), Value::String(payment_type.clone()));

    if payment_type == "bank_transfer" && !channel.is_empty() {
        object.insert("bank_transfer".to_owned(), serde_json::json!({ "bank": channel }));
    }
    if payment_type == "qris" {
        let acquirer = if channel.is_empty() { "gopay".to_owned() } else { channel };
        object.insert("qris".to_owned(), serde_json::json!({ "acquirer": acquirer }));
    }
    if payment_type == "gopay" {
        object.insert("gopay".to_owned(), serde_json::json!({ "enable_callback": true }));
    }
    if payment_type == "shopeepay" {
        object.insert(
            "shopeepay".to_owned(),
            serde_json::json!({ "callback_url": format!("{}/payment/midtrans/shopeepay/callback", app_url()) }),
        );
    }
    if payment_type == "dana" {
        object.insert(
            "dana".to_owned(),
            serde_json::json!({ "callback_url": format!("{}/payment/midtrans/dana/callback", app_url()) }),
        );
    }

    Value::Object(object)
}

async fn charge_midtrans(invoice: &Invoice, charge: Value, locale: &str) -> Result<Value, String> {
    let customer = customer_details(invoice, None, None, "midtrans", locale)
        .await
        .map_err(|failure| failure.message)?;
    let base = serde_json::json!({
        "transaction_details": {
            "order_id": invoice.invoice_number,
            "gross_amount": midtrans_gross_amount(invoice),
        },
        "customer_details": customer,
    });
    let merged = merge_recursive(base, charge);

    save_payloads(
        invoice,
        Some(&merged),
        Some(&serde_json::json!({})),
    )
    .await?;

    Ok(serde_json::json!({}))
}

async fn charge_ipaymu(
    invoice: &Invoice,
    route: &PaymentChannelRoute,
    buyer: Option<&Buyer>,
    actor_id: Option<&str>,
    locale: &str,
) -> Result<Value, String> {
    let _ = customer_details(invoice, buyer, actor_id, "ipaymu", locale)
        .await
        .map_err(|failure| failure.message)?;
    let direct = serde_json::json!({
        "mode": "direct",
        "amount": invoice.subtotal,
        "paymentMethod": route.provider_payment_type,
        "paymentChannel": route.provider_payment_channel.clone().unwrap_or_default(),
        "referenceId": invoice.invoice_number,
        "expired": "1",
        "expiredType": "days",
    });

    save_payloads(invoice, Some(&direct), Some(&serde_json::json!({}))).await?;

    Ok(serde_json::json!({}))
}

async fn save_payloads(
    invoice: &Invoice,
    request: Option<&Value>,
    response: Option<&Value>,
) -> Result<(), String> {
    db::table("invoices")
        .filter(db::col("id").eq(invoice.id.as_str()))
        .update(db::values! {
            gateway_request_payload: request.and_then(serialize_payload),
            gateway_response_payload: response.and_then(serialize_payload),
            updated_at: core_platform::support::instant(),
        })
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub struct ChargeFailure {
    pub message: String,
}

/// `InvoiceCustomerDetailsResolver` for either provider shape.
pub async fn customer_details(
    invoice: &Invoice,
    override_details: Option<&Buyer>,
    actor_id: Option<&str>,
    provider: &str,
    locale: &str,
) -> Result<Value, ChargeFailure> {
    let from_invoiceable = invoiceable_details(invoice).await;
    let effective_actor = actor_id
        .map(str::to_owned)
        .or_else(|| from_invoiceable.owner_id.clone());
    let from_user = match effective_actor {
        Some(id) => user_details(&id).await,
        None => None,
    };

    let name = first_non_empty([
        override_details.map(|details| details.name.clone()),
        from_invoiceable.name.clone(),
        from_user.as_ref().and_then(|details| details.name.clone()),
        Some("Customer".to_owned()),
    ])
    .unwrap_or_else(|| "Customer".to_owned());

    let Some(email) = first_non_empty([
        override_details.map(|details| details.email.clone()),
        from_invoiceable.email.clone(),
        from_user.as_ref().and_then(|details| details.email.clone()),
    ]) else {
        return Err(ChargeFailure {
            message: localization::get(locale, "api/payments.ipaymu.buyer_required"),
        });
    };

    let phone = first_non_empty([
        override_details.map(|details| details.phone.clone()),
        from_invoiceable.phone.clone(),
        from_user.as_ref().and_then(|details| details.phone.clone()),
        Some(buyer_phone_default().await),
    ])
    .unwrap_or_else(default_buyer_phone);

    if provider == "midtrans" {
        Ok(serde_json::json!({
            "first_name": name,
            "email": email,
            "phone": phone,
        }))
    } else {
        Ok(serde_json::json!({
            "name": name,
            "email": email,
            "phone": phone,
        }))
    }
}

struct InvoiceableDetails {
    owner_id: Option<String>,
    name: Option<String>,
    email: Option<String>,
    phone: Option<String>,
}

async fn invoiceable_details(invoice: &Invoice) -> InvoiceableDetails {
    if invoice.is_for_subscription() {
        #[derive(FromRow)]
        struct Row {
            subscriber_name: Option<String>,
            subscriber_email: Option<String>,
            subscriber_phone: Option<String>,
        }
        let row: Option<Row> = db::table("subscriptions")
            .select(["subscriber_name", "subscriber_email", "subscriber_phone"])
            .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
            .first()
            .await
            .ok()
            .flatten();
        return InvoiceableDetails {
            owner_id: None,
            name: row.as_ref().and_then(|row| row.subscriber_name.clone()).and_then(non_empty),
            email: row.as_ref().and_then(|row| row.subscriber_email.clone()).and_then(non_empty),
            phone: row.as_ref().and_then(|row| row.subscriber_phone.clone()).and_then(non_empty),
        };
    }

    let table = if invoice.invoiceable_type.contains("AddonRenewal")
        || invoice.invoiceable_type == "service_addon_renewal"
    {
        "service_addon_renewals"
    } else if invoice.is_for_service_purchase() {
        "service_purchases"
    } else {
        return InvoiceableDetails {
            owner_id: None,
            name: None,
            email: None,
            phone: None,
        };
    };

    #[derive(FromRow)]
    struct Row {
        user_id: Option<String>,
    }
    let row: Option<Row> = db::table(table)
        .select(["user_id"])
        .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
        .first()
        .await
        .ok()
        .flatten();
    let owner_id = row.and_then(|row| row.user_id);
    if let Some(user) = owner_id.as_deref() {
        let details = user_details(user).await;
        return InvoiceableDetails {
            owner_id: Some(user.to_owned()),
            name: details.as_ref().and_then(|details| details.name.clone()),
            email: details.as_ref().and_then(|details| details.email.clone()),
            phone: details.as_ref().and_then(|details| details.phone.clone()),
        };
    }

    InvoiceableDetails {
        owner_id: None,
        name: None,
        email: None,
        phone: None,
    }
}

struct UserDetails {
    name: Option<String>,
    email: Option<String>,
    phone: Option<String>,
}

async fn user_details(user_id: &str) -> Option<UserDetails> {
    #[derive(FromRow)]
    struct Row {
        name: Option<String>,
        email: Option<String>,
    }
    let row: Option<Row> = db::table("users")
        .select(["name", "email"])
        .filter(db::col("id").eq(user_id))
        .first()
        .await
        .ok()
        .flatten();

    row.map(|row| UserDetails {
        name: row.name.and_then(non_empty),
        email: row.email.and_then(non_empty),
        phone: None,
    })
}

fn first_non_empty<const N: usize>(candidates: [Option<String>; N]) -> Option<String> {
    candidates.into_iter().flatten().find_map(non_empty)
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

async fn buyer_phone_default() -> String {
    setting_config_string("payment.default_buyer_phone", default_buyer_phone()).await
}

async fn setting_config_string(path: &str, default: String) -> String {
    let store = CachedSettingsStore {
        table: DatabaseSettingsTable,
    };
    let value = SettingsReader::new(&store).config(path, None).await.ok().flatten();
    match value {
        Some(Value::String(text)) if !text.trim().is_empty() => text,
        Some(Value::Number(number)) => number.to_string(),
        _ => default,
    }
}

fn default_buyer_phone() -> String {
    "081000000000".to_owned()
}

fn app_url() -> String {
    std::env::var("APP_URL")
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_owned()
}

fn midtrans_gross_amount(invoice: &Invoice) -> Value {
    let currency = invoice.currency.trim().to_uppercase();
    let gross = invoice.customer_gross_total;
    if currency.is_empty() || currency == "IDR" {
        Value::from(gross.round() as i64)
    } else {
        Value::from((gross * 100.0).round() / 100.0)
    }
}

fn merge_recursive(base: Value, overlay: Value) -> Value {
    match (base, overlay) {
        (Value::Object(mut base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                if let Some(existing) = base.get(&key).cloned() {
                    base.insert(key, merge_recursive(existing, value));
                } else {
                    base.insert(key, value);
                }
            }
            Value::Object(base)
        }
        (_, overlay) => overlay,
    }
}

fn serialize_payload(value: &Value) -> Option<String> {
    if value.is_null() {
        None
    } else {
        Some(value.to_string())
    }
}

struct Failure {
    message: String,
    http: u16,
}

async fn apply_service_purchase_quantity(
    invoice: &Invoice,
    quantity: i64,
    locale: &str,
) -> laravel::Result<Option<Failure>> {
    if !invoice.is_for_service_purchase() {
        return Ok(Some(Failure {
            message: localization::get(locale, "api/services.quantity_addon_only"),
            http: 422,
        }));
    }

    #[derive(FromRow)]
    struct PurchaseRow {
        service_id: String,
        user_id: String,
        quantity: i64,
        display_currency: String,
    }
    let purchase: Option<PurchaseRow> = db::table("service_purchases")
        .select(["service_id", "user_id", "quantity", "display_currency"])
        .filter(db::col("id").eq(invoice.invoiceable_id.as_str()))
        .first()
        .await?;
    let Some(purchase) = purchase else {
        return Ok(Some(Failure {
            message: localization::get(locale, "api/services.quantity_not_editable"),
            http: 422,
        }));
    };

    let Some(service) = crate::service::model::find(&purchase.service_id)
        .await?
        .filter(|service| service.is_addon_plan())
    else {
        return Ok(Some(Failure {
            message: localization::get(locale, "api/services.quantity_addon_only"),
            http: 422,
        }));
    };

    if purchase.quantity == quantity {
        return Ok(None);
    }

    match update_purchase_quantity(
        &purchase.user_id,
        &service.id,
        &purchase.display_currency,
        quantity,
        invoice,
        locale,
    )
    .await
    {
        Ok(()) => Ok(None),
        Err(error) => Ok(Some(Failure {
            message: error.to_string(),
            http: error.status().as_u16(),
        })),
    }
}

async fn update_purchase_quantity(
    user_id: &str,
    service_id: &str,
    display_currency: &str,
    quantity: i64,
    invoice: &Invoice,
    locale: &str,
) -> laravel::Result<()> {
    let service = crate::service::model::find(service_id)
        .await?
        .ok_or_else(crate::service::ledger::data_not_found)?;

    if quantity < 1 || quantity > crate::service::checkout::DEFAULT_MAX_QUANTITY {
        let message = localization::get_with(
            locale,
            "api/services.quantity_out_of_range",
            &[(":max", crate::service::checkout::DEFAULT_MAX_QUANTITY.to_string())],
        );
        return Err(domain_error(message, 422));
    }
    crate::service::checkout::assert_addon_unit_purchase_allowed(user_id).await?;

    let currency = display_currency.trim().to_uppercase();
    let price = crate::service::model::price_for(service_id, &currency)
        .await?
        .ok_or_else(|| {
            domain_error(
                localization::get_with(
                    locale,
                    "api/services.price_not_found",
                    &[(":currency", currency.clone())],
                ),
                422,
            )
        })?;
    let plan_quote = crate::service::quote::quote(&service, user_id, price.amount).await?;
    let charge_amount = crate::service::quote::round_to(plan_quote.charge_amount * quantity as f64, 2);
    let conversion = if charge_amount <= 0.0 {
        crate::currency::exchange_rates::Conversion {
            rate: 1.0,
            provider: "zero_charge".to_owned(),
            fetched_at: core_platform::support::instant(),
            amount: 0.0,
            from: currency.clone(),
            to: crate::currency::exchange_rates::SETTLEMENT_CURRENCY.to_owned(),
            snapshot_id: None,
        }
    } else {
        crate::currency::exchange_rates::convert(
            &crate::currency::exchange_rates::ExchangeRateSettings::default(),
            charge_amount,
            &currency,
            None,
        )
        .await?
    };

    let purchase = crate::service::ledger::purchase_find_or_fail(&invoice.invoiceable_id).await?;
    crate::service::fulfillment_service::update_quantity(
        &purchase,
        quantity,
        price.amount,
        &plan_quote,
        &conversion,
    )
    .await?;

    let settlement = conversion.to.trim().to_uppercase();
    let amount = if settlement == "IDR" {
        conversion.amount.round()
    } else {
        (conversion.amount * 100.0).round() / 100.0
    };
    db::table("invoices")
        .filter(db::col("id").eq(invoice.id.as_str()))
        .update(db::values! {
            subtotal: amount,
            payment_channel_fee: 0.0,
            customer_gross_total: amount,
            payment_channel_route_id: Option::<String>::None,
            payment_channel_route_snapshot_id: Option::<String>::None,
            updated_at: core_platform::support::instant(),
        })
        .await?;

    Ok(())
}

fn domain_error(message: String, http: u16) -> laravel::Error {
    core_platform::support::envelope::error_of(message, http, None)
}
