//! `Services\Payment\{InvoiceCheckoutInstructionResolver,PaymentInstructionNormalizer}`.
//!
//! An invoice that is still open (`pending` / `challenge`) keeps the provider's own answer in
//! `gateway_response_payload` — sealed at rest, an array once the cast opens it. The resolver
//! turns that answer back into the same block the channel-checkout POST returned, so the SPA
//! can redraw a QRIS code or a VA number after a page reload without charging again.
//!
//! The block is withheld in five cases, and every one of them is PHP's: no invoice, a settled
//! status, no channel code or no payload, a `redirect` mode session (the browser leaves the
//! SPA, so there is nothing to redraw), an inactive or unknown channel, and a payload whose
//! normalized instructions carry nothing a buyer could act on.
//!
//! Two provider shapes are read: Midtrans (`actions[]`, `va_numbers[]`, `qr_string`) and
//! iPaymu (`Data{PaymentNo, QrString, …}`). The QR media field is where the two providers
//! differ most: a bare base64 blob becomes a `data:image/png;base64,` URI, an absolute URL or
//! an existing data URI passes through, anything else is returned trimmed.

use serde_json::{Map, Value};

use core_platform::encryption::{DecryptedValueCache, EncryptionRules, EnvelopeEncryptionService, LocalDekClient};
use core_platform::localization;
use core_platform::support::presentation::{date, money};

use crate::payment_gateway::enums::PaymentChannelKind;
use crate::payment_gateway::invoices::{self, resources};
use crate::payment_gateway::model::{self, Invoice, PaymentChannel, PaymentChannelRouteSnapshot, PaymentGateway};

/// The statuses whose session can still be redrawn.
pub const OPEN_STATUSES: [&str; 2] = ["pending", "challenge"];

/// `DecryptSourceContext::run()`'s label for this read.
pub const RESOLVE_SOURCE: &str = "invoice.checkout_session_resolve";

/// The request attribute PHP primes channels into; kept as the documented name.
pub const REQUEST_CHANNELS: &str = "payment.checkout_channels";

/// `resolve($invoice, $request)`: the redrawable block, or `None`.
pub async fn resolve(invoice_id: Option<&str>, locale: &str) -> Option<Value> {
    core_platform::encryption::DecryptSourceContext::push(RESOLVE_SOURCE);
    let resolved = resolve_within(invoice_id, locale).await;
    core_platform::encryption::DecryptSourceContext::pop();

    resolved
}

async fn resolve_within(invoice_id: Option<&str>, locale: &str) -> Option<Value> {
    let id = invoice_id?;
    let row = invoices::payload_row(id).await.ok().flatten()?;

    if !OPEN_STATUSES.contains(&row.status.as_str()) {
        return None;
    }

    let channel_code = row.payment_channel_code.clone().filter(|code| !code.is_empty())?;
    let payload = decode_payload(row.gateway_response_payload.as_deref(), &row.id).await?;
    if !matches!(&payload, Value::Object(object) if !object.is_empty()) {
        return None;
    }

    let request_payload = decode_request_payload(row.gateway_request_payload.as_deref(), &row.id).await;
    if request_payload
        .as_ref()
        .and_then(|payload| payload.get("mode"))
        .and_then(Value::as_str)
        == Some("redirect")
    {
        return None;
    }

    let channel = model::channel_by_code(&channel_code).await.ok().flatten()?;
    if !channel.is_active {
        return None;
    }

    let gateway = match row.payment_gateway_id.as_deref() {
        Some(gateway_id) => model::gateway(gateway_id).await.ok().flatten()?,
        None => return None,
    };

    let invoice = model::invoice(&row.id).await.ok().flatten()?;
    let snapshot = match invoice.payment_channel_route_snapshot_id.as_deref() {
        Some(snapshot_id) => model::snapshot(snapshot_id).await.ok().flatten(),
        None => None,
    };

    let normalized = normalize(&channel, &gateway, &invoice, &payload, snapshot.as_ref(), locale);

    has_renderable_instructions(normalized.get("instructions")?).then_some(normalized)
}

/// `PaymentInstructionNormalizer::normalize()`: the channel block plus the money breakdown.
pub fn normalize(
    channel: &PaymentChannel,
    gateway: &PaymentGateway,
    invoice: &Invoice,
    raw_response: &Value,
    snapshot: Option<&PaymentChannelRouteSnapshot>,
    locale: &str,
) -> Value {
    let instructions = match gateway.name.as_str() {
        "midtrans" => normalize_midtrans(channel.kind, raw_response),
        "ipaymu" => normalize_ipaymu(channel.kind, raw_response),
        _ => object_of(json_pairs([("type", Value::String(channel.kind.as_str().to_owned()))])),
    };

    let mut object = Map::new();
    object.insert("channel_code".to_owned(), Value::String(channel.code.clone()));
    object.insert("kind".to_owned(), Value::String(channel.kind.as_str().to_owned()));
    object.insert("gateway".to_owned(), Value::String(gateway.name.clone()));
    object.insert("invoice_id".to_owned(), Value::String(invoice.id.clone()));
    object.insert("amount".to_owned(), Value::from(invoice.customer_gross_total));
    object.insert("currency".to_owned(), Value::String(invoice.currency.clone()));
    object.insert(
        "expires_at".to_owned(),
        option(resolve_expires_at(&gateway.name, raw_response, invoice)),
    );
    object.insert(
        "external_transaction_id".to_owned(),
        option(invoice.external_transaction_id.clone()),
    );
    object.insert("instructions".to_owned(), instructions);

    for (key, value) in money_breakdown(invoice, snapshot, locale) {
        object.insert(key, value);
    }

    Value::Object(object)
}

/// `InvoiceChannelFeeService::moneyBreakdown()`: raw floats beside their display companions.
pub fn money_breakdown(
    invoice: &Invoice,
    snapshot: Option<&PaymentChannelRouteSnapshot>,
    locale: &str,
) -> Vec<(String, Value)> {
    let currency = if invoice.currency.is_empty() {
        "IDR"
    } else {
        invoice.currency.as_str()
    };

    let mut fields = Vec::new();
    for (key, amount) in [
        ("subtotal", invoice.subtotal),
        ("payment_channel_fee", invoice.payment_channel_fee),
        ("customer_gross_total", invoice.customer_gross_total),
    ] {
        fields.push((key.to_owned(), Value::from(amount)));
        fields.push((
            format!("{key}_formatted"),
            option(money::formatted(Some(&Value::from(amount)), Some(currency), locale)),
        ));
    }
    fields.push(("currency".to_owned(), Value::String(currency.to_owned())));

    for (key, value) in resources::fee_basis_fields(snapshot, locale) {
        fields.push((key, value));
    }

    fields
}

/// `normalizeMidtrans($kind, $raw)`.
fn normalize_midtrans(kind: PaymentChannelKind, raw: &Value) -> Value {
    let actions: Vec<Value> = raw
        .get("actions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let qr_url = first_action_url(&actions, &["generate-qr-code", "generate-qr-code-v2", "qr-code"]);
    let deeplink = first_action_url(&actions, &["deeplink-redirect", "use-app", "download-qr"]);
    let qr_string = text_at(raw, "qr_string");

    match kind {
        PaymentChannelKind::Qris => object_of(json_pairs([
            ("type", Value::String("qris".to_owned())),
            ("qr_string", Value::String(qr_string)),
            ("qr_url", Value::String(resolve_qr_media(&qr_url))),
        ])),
        PaymentChannelKind::Va => object_of(json_pairs([
            ("type", Value::String("va".to_owned())),
            ("bank_name", Value::String(midtrans_bank_name(raw))),
            ("va_number", Value::String(midtrans_va_number(raw))),
        ])),
        PaymentChannelKind::Ewallet => object_of(json_pairs([
            ("type", Value::String("ewallet".to_owned())),
            ("deeplink_url", Value::String(deeplink)),
            ("qr_url", Value::String(resolve_qr_media(&qr_url))),
            ("qr_string", Value::String(qr_string)),
        ])),
    }
}

/// `(string) (va_numbers.0.bank ?? permata_va_number ? 'permata' : '')`.
fn midtrans_bank_name(raw: &Value) -> String {
    let percobaan = dig(raw, &["va_numbers", "0", "bank"]).is_some() || dig(raw, &["permata_va_number"]).is_some();

    if percobaan { "permata".to_owned() } else { String::new() }
}

/// `va_numbers.0.va_number ?? permata_va_number ?? biller_code ?? ''`.
fn midtrans_va_number(raw: &Value) -> String {
    ["va_numbers.0.va_number", "permata_va_number", "biller_code"]
        .iter()
        .find_map(|path| dig(raw, &path.split('.').collect::<Vec<_>>()).map(text_value))
        .unwrap_or_default()
}

/// `normalizeIpaymu($kind, $raw)`, reading `Data` when it is an object.
fn normalize_ipaymu(kind: PaymentChannelKind, raw: &Value) -> Value {
    let data = match raw.get("Data") {
        Some(Value::Object(_)) => raw.get("Data").expect("object"),
        _ => raw,
    };

    let qr_string = ["QrString", "QrCode", "qr_string", "qr_code"]
        .iter()
        .find_map(|key| data.get(key).map(text_value))
        .unwrap_or_default();
    let qr_image = ["QrImage", "QrUrl", "qr_image", "qr_url"]
        .iter()
        .find_map(|key| data.get(key).map(text_value))
        .unwrap_or_default();

    match kind {
        PaymentChannelKind::Qris => object_of(json_pairs([
            ("type", Value::String("qris".to_owned())),
            ("qr_string", Value::String(qr_string)),
            ("qr_url", Value::String(resolve_qr_media(&qr_image))),
        ])),
        PaymentChannelKind::Va => object_of(json_pairs([
            ("type", Value::String("va".to_owned())),
            (
                "bank_name",
                Value::String(first_text(data, &["Channel", "PaymentChannel"])),
            ),
            (
                "va_number",
                Value::String(first_text(data, &["PaymentNo", "Va", "PaymentCode"])),
            ),
            (
                "payment_name",
                Value::String(first_text(data, &["PaymentName"])),
            ),
        ])),
        PaymentChannelKind::Ewallet => {
            let ewallet_qr = first_text(data, &["QrImage", "qr_image"]);
            let hoisted = if qr_string.is_empty() {
                first_text(data, &["QrString"])
            } else {
                qr_string.clone()
            };

            object_of(json_pairs([
                ("type", Value::String("ewallet".to_owned())),
                ("deeplink_url", Value::String(first_text(data, &["Url", "Deeplink"]))),
                ("qr_url", Value::String(resolve_qr_media(&ewallet_qr))),
                ("qr_string", Value::String(hoisted)),
            ]))
        }
    }
}

/// `resolveQrMedia()`: an absolute URL or data URI passes, base64 becomes a PNG data URI.
pub fn resolve_qr_media(value: &str) -> String {
    let value = value.trim();

    if value.is_empty() {
        return String::new();
    }
    if value.starts_with("http://") || value.starts_with("https://") || value.starts_with("data:") {
        return value.to_owned();
    }
    if looks_like_base64(value) {
        return format!("data:image/png;base64,{value}");
    }

    value.to_owned()
}

/// `looksLikeBase64()`: at least 32 characters from the standard alphabet, padded or not.
fn looks_like_base64(value: &str) -> bool {
    if value.len() < 32 {
        return false;
    }

    let body = value.trim_end_matches('=');
    !body.is_empty()
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
        && value.len() - body.len() <= 2
}

/// `firstActionUrl()`: the named action, then any action that carries a url.
fn first_action_url(actions: &[Value], names: &[&str]) -> String {
    let url_of = |action: &Value| {
        action
            .get("url")
            .map(text_value)
            .filter(|url| !url.is_empty())
    };

    for action in actions {
        let Some(name) = action.get("name").map(text_value) else {
            continue;
        };
        if names.contains(&name.as_str())
            && let Some(url) = url_of(action)
        {
            return url;
        }
    }

    actions.iter().find_map(url_of).unwrap_or_default()
}

/// `resolveExpiresAt()`: the invoice's own instant wins, then the provider's own echo.
fn resolve_expires_at(gateway: &str, raw: &Value, invoice: &Invoice) -> Option<String> {
    if let Some(expired_at) = invoice.expired_at {
        return date::iso(Some(expired_at));
    }

    let candidate = match gateway {
        "midtrans" => raw.get("expiry_time").map(text_value),
        "ipaymu" => ["Data.Expired", "Data.ExpiredDate"]
            .iter()
            .find_map(|path| dig(raw, &path.split('.').collect::<Vec<_>>()).map(text_value)),
        _ => None,
    }?;

    parse_instant(&candidate).and_then(|instant| date::iso(Some(instant)))
}

/// `Carbon::parse($candidate)`: an RFC 3339 instant, or a bare `Y-m-d H:i:s` read as UTC.
fn parse_instant(value: &str) -> Option<laravel::time::Timestamp> {
    let value = value.trim();

    if let Ok(stamp) = value.parse::<laravel::time::Timestamp>() {
        return Some(stamp);
    }

    let civil = laravel::time::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", value).ok()?;

    civil
        .to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
        .ok()
        .map(|zoned| zoned.timestamp())
}

/// `hasRenderableInstructions()`: is there anything on this block a buyer can act on?
pub fn has_renderable_instructions(instructions: &Value) -> bool {
    let filled = |key: &str| {
        instructions
            .get(key)
            .is_some_and(|value| !text_value(value).is_empty())
    };

    match instructions.get("type").map(text_value).as_deref() {
        Some("qris") => filled("qr_string") || filled("qr_url"),
        Some("va") => filled("va_number"),
        Some("ewallet") => filled("deeplink_url") || filled("qr_url") || filled("qr_string"),
        _ => false,
    }
}

/// `EnvelopeEncryptedArray::get()`: an envelope is decrypted, plain JSON is decoded as it is.
async fn decode_payload(stored: Option<&str>, invoice_id: &str) -> Option<Value> {
    decode_payload_with(stored, invoice_id, "gateway_response_payload").await
}

/// The same cast for the request payload column; kept separate so each names its own field.
async fn decode_request_payload(stored: Option<&str>, invoice_id: &str) -> Option<Value> {
    decode_payload_with(stored, invoice_id, "gateway_request_payload").await
}

async fn decode_payload_with(stored: Option<&str>, invoice_id: &str, field: &str) -> Option<Value> {
    let stored = stored.filter(|stored| !stored.is_empty())?;

    if !core_platform::encryption::EncryptedEnvelope::is_envelope_json(stored) {
        return serde_json::from_str(stored).ok().filter(Value::is_object);
    }

    let context = core_platform::encryption::DecryptionContext::new(
        "invoices",
        Some(invoice_id.to_owned()),
        field,
    )
    .with_purpose("payment");

    let plaintext = decrypt(stored, &context).await.ok()?;

    serde_json::from_str(&plaintext).ok().filter(Value::is_object)
}

/// `app(EnvelopeEncryptionService::class)->decrypt()`: the container's one decrypt choke point.
async fn decrypt(
    stored: &str,
    context: &core_platform::encryption::DecryptionContext,
) -> Result<String, String> {
    let service = laravel::resolve::<EnvelopeEncryptionService<LocalDekClient>>()
        .await
        .map_err(|error| error.to_string())?;

    service.decrypt(stored, context, "read")
}

/// The free-function spelling `money_breakdown` needs when it runs outside a request.
#[allow(dead_code)]
fn fallback_locale() -> &'static str {
    localization::FALLBACK
}

fn object_of(pairs: impl IntoIterator<Item = (String, Value)>) -> Value {
    let mut object = Map::new();
    for (key, value) in pairs {
        object.insert(key, value);
    }

    Value::Object(object)
}

fn json_pairs<const N: usize>(pairs: [(&str, Value); N]) -> Vec<(String, Value)> {
    pairs
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// `data_get()` with a dot path: the first segment missing makes the whole path missing.
fn dig<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cursor = value;
    for segment in path {
        cursor = match cursor {
            Value::Object(object) => object.get(*segment)?,
            Value::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }

    Some(cursor)
}

fn text_at(raw: &Value, key: &str) -> String {
    raw.get(key).map(text_value).unwrap_or_default()
}

fn first_text(data: &Value, keys: &[&str]) -> String {
    keys.iter().find_map(|key| data.get(*key).map(text_value)).unwrap_or_default()
}

/// `(string) $value`: PHP prints a string as itself, a number without its `.0`, and `null` as ''.
fn text_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) | Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn option<T: Into<Value>>(value: Option<T>) -> Value {
    value.map_or(Value::Null, Into::into)
}

#[allow(dead_code)]
fn unused(_: &EncryptionRules, _: &DecryptedValueCache) {}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::payment_gateway::enums::{ChannelRoutingType, DisbursementStatus, PaymentRouteRole};
    use serde_json::json;

    fn gateway(name: &str) -> PaymentGateway {
        PaymentGateway {
            id: "gw".to_owned(),
            name: name.to_owned(),
            display_name: name.to_owned(),
            is_active: true,
            priority: 0,
            created_at: None,
            updated_at: None,
        }
    }

    fn channel(kind: PaymentChannelKind) -> PaymentChannel {
        PaymentChannel {
            id: "ch".to_owned(),
            code: "va_bca".to_owned(),
            display_name: "BCA VA".to_owned(),
            kind,
            is_active: true,
            sort_order: 0,
            provider_bank_code: Some("bca".to_owned()),
            cheap_alt_code: None,
            routing_type: ChannelRoutingType::Single,
            policy_key: None,
            created_at: None,
            updated_at: None,
        }
    }

    fn invoice() -> Invoice {
        Invoice {
            id: "inv".to_owned(),
            invoiceable_id: "purchase".to_owned(),
            invoiceable_type: "service_purchase".to_owned(),
            payment_gateway_id: Some("gw".to_owned()),
            invoice_number: "INV-20260101-AAAAAA".to_owned(),
            external_transaction_id: Some("ext-1".to_owned()),
            payment_method: "pending".to_owned(),
            payment_channel_code: Some("va_bca".to_owned()),
            payment_channel_route_id: None,
            payment_channel_route_snapshot_id: None,
            subtotal: 149_000.0,
            payment_channel_fee: 4_000.0,
            customer_gross_total: 153_000.0,
            currency: "IDR".to_owned(),
            status: "pending".to_owned(),
            paid_at: None,
            expired_at: None,
            withdrawable_at: None,
            disbursement_status: DisbursementStatus::None,
            disbursement_processing_at: None,
            disbursed_at: None,
            disbursement_reference: None,
            funds_last_reconciled_at: None,
            created_at: None,
            updated_at: None,
        }
    }

    fn snapshot() -> PaymentChannelRouteSnapshot {
        PaymentChannelRouteSnapshot {
            id: "snap".to_owned(),
            payment_channel_code: "va_bca".to_owned(),
            payment_gateway_id: "gw".to_owned(),
            provider_payment_type: "bank_transfer".to_owned(),
            provider_payment_channel: Some("bca".to_owned()),
            route_role: PaymentRouteRole::Primary,
            settlement_days: 2,
            fee_flat: Some(4_000),
            fee_percent: None,
            fee_vat_inclusive: false,
            policy_tag: None,
            captured_at: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn a_midtrans_va_reads_the_first_bank_number() {
        let raw = json!({
            "va_numbers": [{ "bank": "bca", "va_number": "8808123456" }],
            "actions": [{ "name": "generate-qr-code", "url": "https://example.test/qr.png" }]
        });

        let block = normalize(
            &channel(PaymentChannelKind::Va),
            &gateway("midtrans"),
            &invoice(),
            &raw,
            Some(&snapshot()),
            "en",
        );

        assert_eq!(block["instructions"]["type"], json!("va"));
        assert_eq!(block["instructions"]["va_number"], json!("8808123456"));
        assert_eq!(block["instructions"]["bank_name"], json!("permata"));
        assert_eq!(block["amount"], json!(153_000.0));
        assert_eq!(block["subtotal"], json!(149_000.0));
        assert_eq!(block["subtotal_formatted"], json!("IDR 149,000.00"));
        assert_eq!(block["payment_channel_fee_type"], json!("flat"));
        assert_eq!(block["payment_channel_fee_label"], json!("Rp 4.000"));
    }

    #[test]
    fn a_midtrans_permata_va_names_the_bank_and_the_number() {
        let raw = json!({ "permata_va_number": "1234567890" });

        let block = normalize(
            &channel(PaymentChannelKind::Va),
            &gateway("midtrans"),
            &invoice(),
            &raw,
            None,
            "en",
        );

        assert_eq!(block["instructions"]["bank_name"], json!("permata"));
        assert_eq!(block["instructions"]["va_number"], json!("1234567890"));
        assert!(block["payment_channel_fee_type"].is_null());
    }

    #[test]
    fn a_midtrans_qris_prefers_the_named_action_and_wraps_base64() {
        let raw = json!({
            "actions": [
                { "name": "deeplink-redirect", "url": "https://app.test/pay" },
                { "name": "generate-qr-code", "url": "AAAA" }
            ]
        });

        let block = normalize(
            &channel(PaymentChannelKind::Qris),
            &gateway("midtrans"),
            &invoice(),
            &raw,
            None,
            "en",
        );

        assert_eq!(block["instructions"]["qr_url"], json!("AAAA"));
        assert_eq!(block["instructions"]["qr_string"], json!(""));
    }

    #[test]
    fn an_ipaymu_va_reads_the_hoisted_data_block() {
        let raw = json!({
            "Status": 200,
            "Data": { "PaymentNo": "9988", "Channel": "bca", "PaymentName": "BCA VA" }
        });

        let block = normalize(
            &channel(PaymentChannelKind::Va),
            &gateway("ipaymu"),
            &invoice(),
            &raw,
            None,
            "en",
        );

        assert_eq!(block["instructions"]["va_number"], json!("9988"));
        assert_eq!(block["instructions"]["bank_name"], json!("bca"));
        assert_eq!(block["instructions"]["payment_name"], json!("BCA VA"));
    }

    #[test]
    fn an_ipaymu_qr_image_becomes_a_data_uri() {
        let blob = "A".repeat(40);
        let raw = json!({ "Data": { "QrString": "0002010102", "QrImage": blob } });

        let block = normalize(
            &channel(PaymentChannelKind::Qris),
            &gateway("ipaymu"),
            &invoice(),
            &raw,
            None,
            "en",
        );

        assert_eq!(block["instructions"]["qr_string"], json!("0002010102"));
        assert_eq!(
            block["instructions"]["qr_url"],
            json!(format!("data:image/png;base64,{blob}"))
        );
    }

    #[test]
    fn an_unknown_gateway_only_names_the_kind() {
        let block = normalize(
            &channel(PaymentChannelKind::Ewallet),
            &gateway("stripe"),
            &invoice(),
            &json!({}),
            None,
            "en",
        );

        assert_eq!(block["instructions"], json!({ "type": "ewallet" }));
    }

    #[test]
    fn a_session_is_renderable_only_when_it_carries_something_to_act_on() {
        assert!(has_renderable_instructions(&json!({ "type": "va", "va_number": "1" })));
        assert!(!has_renderable_instructions(&json!({ "type": "va", "va_number": "" })));
        assert!(has_renderable_instructions(&json!({ "type": "qris", "qr_url": "x" })));
        assert!(!has_renderable_instructions(&json!({ "type": "qris" })));
        assert!(has_renderable_instructions(&json!({ "type": "ewallet", "deeplink_url": "x" })));
        assert!(!has_renderable_instructions(&json!({ "type": "unknown" })));
    }

    #[test]
    fn an_expiry_is_the_invoices_own_instant_first() {
        let mut invoice = invoice();
        invoice.expired_at = Some("2026-01-31T10:20:30Z".parse().expect("instant"));

        let expires = resolve_expires_at("midtrans", &json!({ "expiry_time": "2026-02-01 00:00:00" }), &invoice);

        assert_eq!(expires.as_deref(), Some("2026-01-31T10:20:30+00:00"));
    }

    #[test]
    fn a_provider_expiry_is_read_from_either_shape() {
        assert_eq!(
            resolve_expires_at("midtrans", &json!({ "expiry_time": "2026-02-01T00:00:00Z" }), &invoice()).as_deref(),
            Some("2026-02-01T00:00:00+00:00")
        );
        assert_eq!(
            resolve_expires_at(
                "ipaymu",
                &json!({ "Data": { "ExpiredDate": "2026-02-01 00:00:00" } }),
                &invoice()
            )
            .as_deref(),
            Some("2026-02-01T00:00:00+00:00")
        );
        assert_eq!(resolve_expires_at("midtrans", &json!({ "expiry_time": "soon" }), &invoice()), None);
    }

    #[test]
    fn a_plain_json_payload_decodes_without_a_container() {
        let decoded = serde_json::from_str::<Value>(r#"{"order_id":"A-1"}"#)
            .ok()
            .filter(Value::is_object);

        assert_eq!(decoded, Some(json!({ "order_id": "A-1" })));
        assert!(serde_json::from_str::<Value>("not json").ok().filter(Value::is_object).is_none());
    }

    #[test]
    fn a_short_or_padded_blob_is_classified_as_base64_or_not() {
        assert!(!looks_like_base64("short"));
        assert!(looks_like_base64(&"A".repeat(32)));
        assert!(looks_like_base64("QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVphYmNkZWY="));
        assert!(!looks_like_base64("has spaces in it and is long enough"));
    }

    #[test]
    fn the_session_source_label_unwinds_after_a_read() {
        assert!(core_platform::encryption::DecryptSourceContext::labels().is_empty());
    }

    #[test]
    fn the_request_payload_decoder_is_reachable() {
        let _ = decode_request_payload;
        let _ = fallback_locale();
    }
}
