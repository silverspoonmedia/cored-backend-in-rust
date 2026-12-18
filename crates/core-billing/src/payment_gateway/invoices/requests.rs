//! `Http\Requests\{IndexInvoiceRequest,ExportInvoiceRequest,PaymentIncomeRequest}`, in the
//! oracle's rule order.
//!
//! Every list/export query is validated from the query string, so the 422 `errors` object
//! reads exactly as PHP writes it: `display_mode` first (`listDisplayModeRules()`), then the
//! paging trio, then the export's status and date window, then the income filters. An empty
//! value (`status=`, `paid_from=`) is `nullable`, which is how `sometimes|nullable` reads a
//! blank form field.

use serde_json::Value;

use core_platform::identity::requests::FieldErrors;
use core_platform::localization;
use core_platform::settings::Incoming;

/// The statuses an export may filter on (`Rule::in([...])`).
pub const EXPORT_STATUSES: [&str; 7] = [
    "pending",
    "challenge",
    "paid",
    "expired",
    "cancelled",
    "failed",
    "partially_refunded",
];

/// The income bases (`paid_at` is the default, `withdrawable_at` the settlement view).
pub const INCOME_BASES: [&str; 2] = ["paid_at", "withdrawable_at"];

/// The gateway names an income filter may name.
pub const INCOME_GATEWAYS: [&str; 2] = ["midtrans", "ipaymu"];

/// `IndexInvoiceRequest`: `display_mode` (`query`), `page`, `per_page`, `search`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexInvoice {
    pub display_mode: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
}

impl IndexInvoice {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        errors.one_of(input, "display_mode", &["query"], locale);
        errors.integer(input, "page", Some(1), None, locale);
        errors.integer(input, "per_page", Some(1), Some(100), locale);
        errors.bounded_string(input, "search", 255, locale);

        errors.finish()?;

        Ok(Self {
            display_mode: text(input, "display_mode"),
            page: integer(input, "page"),
            per_page: integer(input, "per_page"),
            search: text(input, "search"),
        })
    }

    /// `wantsQueryPaging()`: `page`, `per_page`, or a filled `search`.
    pub fn wants_query_paging(&self) -> bool {
        self.page.is_some()
            || self.per_page.is_some()
            || self.search.as_deref().is_some_and(|search| !search.trim().is_empty())
    }

    /// The `ListQuery` the in-memory paginator reads.
    pub fn list_query(&self) -> core_platform::support::pagination::ListQuery {
        core_platform::support::pagination::ListQuery::new(self.search.clone(), self.per_page, self.page)
    }
}

/// `ExportInvoiceRequest`: `status`, `paid_from`, `paid_to` (`after_or_equal:paid_from`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportInvoice {
    pub status: Option<String>,
    pub paid_from: Option<String>,
    pub paid_to: Option<String>,
}

impl ExportInvoice {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        // `sometimes|nullable|string|Rule::in(...)`: a blank value is absent, not an `in` miss.
        let status = errors.nullable_one_of(input, "status", &EXPORT_STATUSES, locale);
        let paid_from = errors.date(input, "paid_from", locale);
        let paid_to = errors.date(input, "paid_to", locale);

        errors.after_or_equal("paid_to", paid_to.as_deref(), "paid_from", paid_from.as_deref(), locale);
        errors.finish()?;

        Ok(Self {
            status,
            paid_from,
            paid_to,
        })
    }
}

/// `PaymentIncomeRequest`: `from`, `to` (`after_or_equal:from`), `basis`, `gateway`, `per_page`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentIncome {
    pub from: Option<String>,
    pub to: Option<String>,
    pub basis: Option<String>,
    pub gateway: Option<String>,
    pub per_page: Option<i64>,
}

impl PaymentIncome {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let from = errors.date(input, "from", locale);
        let to = errors.date(input, "to", locale);
        errors.after_or_equal("to", to.as_deref(), "from", from.as_deref(), locale);
        let basis = errors.nullable_one_of(input, "basis", &INCOME_BASES, locale);
        let gateway = errors.nullable_one_of(input, "gateway", &INCOME_GATEWAYS, locale);
        errors.integer(input, "per_page", Some(1), Some(100), locale);

        errors.finish()?;

        Ok(Self {
            from,
            to,
            basis,
            gateway,
            per_page: integer(input, "per_page"),
        })
    }

    /// `resolveBasis()`: anything but `withdrawable_at` reads `paid_at`.
    pub fn resolved_basis(&self) -> &str {
        match self.basis.as_deref() {
            Some("withdrawable_at") => "withdrawable_at",
            _ => "paid_at",
        }
    }

    /// `min(100, max(1, (int) $request->input('per_page', 20)))`.
    pub fn per_page_or_default(&self) -> u32 {
        match self.per_page {
            Some(value) => value.clamp(1, 100) as u32,
            None => 20,
        }
    }

    /// `$request->filters()`: `only(['from', 'to', 'basis', 'gateway'])`.
    pub fn filters(&self) -> IncomeFilters {
        IncomeFilters {
            from: self.from.clone(),
            to: self.to.clone(),
            basis: self.basis.clone(),
            gateway: self.gateway.clone(),
        }
    }
}

/// The four filter fields `PaymentIncomeAnalyticsService` consumes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IncomeFilters {
    pub from: Option<String>,
    pub to: Option<String>,
    pub basis: Option<String>,
    pub gateway: Option<String>,
}

impl IncomeFilters {
    /// `resolveBasis()`.
    pub fn resolved_basis(&self) -> &str {
        match self.basis.as_deref() {
            Some("withdrawable_at") => "withdrawable_at",
            _ => "paid_at",
        }
    }
}

/// `InvoiceChannelCheckoutRequest`: the channel code, an optional quantity, and the buyer
/// block when the caller overrides customer details.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceChannelCheckout {
    pub channel_code: String,
    pub quantity: Option<i64>,
    pub buyer: Option<InvoiceCheckoutBuyer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceCheckoutBuyer {
    pub name: String,
    pub email: String,
    pub phone: String,
}

impl InvoiceChannelCheckout {
    pub async fn validate(
        input: &Incoming,
        locale: &str,
        max_quantity: i64,
    ) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        let channel_code = errors.required_bounded_string(input, "channel_code", 64, locale);
        if let Some(code) = channel_code.as_deref()
            && !payment_channel_exists(code).await
        {
            errors.add("channel_code", message(locale, "validation.exists", "channel_code"));
        }

        let quantity = errors.integer(input, "quantity", Some(1), Some(max_quantity), locale);

        let buyer_value = input.get("buyer");
        let buyer_is_array = buyer_value.as_ref().is_some_and(Value::is_object);
        // `required_with:buyer` fires only when `buyer` passes `required`: a non-empty array.
        let buyer_present = buyer_value
            .as_ref()
            .is_some_and(|value| !is_blank_for_required(value));
        if buyer_present && !buyer_is_array {
            errors.add("buyer", message(locale, "validation.array", "buyer"));
        }

        let nested_value = if buyer_is_array {
            buyer_value.clone().unwrap_or(Value::Null)
        } else {
            Value::Object(serde_json::Map::new())
        };
        let nested = Incoming::Json(nested_value);
        let name = errors.required_with_string(&nested, "buyer.name", 255, locale, buyer_present);
        let email = errors.required_with_email(&nested, "buyer.email", 255, locale, buyer_present);
        let phone = errors.required_with_string(&nested, "buyer.phone", 32, locale, buyer_present);

        errors.finish()?;

        let buyer = buyer_is_array.then(|| InvoiceCheckoutBuyer {
            name: name.unwrap_or_default(),
            email: email.unwrap_or_default(),
            phone: phone.unwrap_or_default(),
        });

        Ok(Self {
            channel_code: channel_code.unwrap_or_default(),
            quantity,
            buyer,
        })
    }

    /// The buyer-rule half without the `exists` lookup, so a unit test can assert the nested
    /// `required_with:buyer` messages without a database.
    pub fn validate_buyer_rules(input: &Incoming, locale: &str, max_quantity: i64) -> Result<(), FieldErrors> {
        let mut errors = Errors::default();

        let _ = errors.required_bounded_string(input, "channel_code", 64, locale);
        let _ = errors.integer(input, "quantity", Some(1), Some(max_quantity), locale);

        let buyer_value = input.get("buyer");
        let buyer_is_array = buyer_value.as_ref().is_some_and(Value::is_object);
        let buyer_present = buyer_value
            .as_ref()
            .is_some_and(|value| !is_blank_for_required(value));
        if buyer_present && !buyer_is_array {
            errors.add("buyer", message(locale, "validation.array", "buyer"));
        }

        let nested_value = if buyer_is_array {
            buyer_value.clone().unwrap_or(Value::Null)
        } else {
            Value::Object(serde_json::Map::new())
        };
        let nested = Incoming::Json(nested_value);
        let _ = errors.required_with_string(&nested, "buyer.name", 255, locale, buyer_present);
        let _ = errors.required_with_email(&nested, "buyer.email", 255, locale, buyer_present);
        let _ = errors.required_with_string(&nested, "buyer.phone", 32, locale, buyer_present);

        errors.finish()
    }
}

async fn payment_channel_exists(code: &str) -> bool {
    laravel::db::table("payment_channels")
        .select(["id"])
        .filter(laravel::db::col("code").eq(code))
        .exists()
        .await
        .unwrap_or(false)
}

/// The `errors` object being built, in rule order.
#[derive(Default)]
struct Errors(Vec<(String, Vec<String>)>);

impl Errors {
    fn add(&mut self, field: &str, message: String) {
        match self.0.iter_mut().find(|(name, _)| name == field) {
            Some((_, messages)) => messages.push(message),
            None => self.0.push((field.to_owned(), vec![message])),
        }
    }

    fn finish(&self) -> Result<(), FieldErrors> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(FieldErrors::from_pairs(self.0.clone()))
    }

    /// `sometimes|nullable|string|Rule::in([...])`: absent, `null`, or blank is "not sent".
    fn nullable_one_of(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }

        let Some(value) = text(input, field) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !allowed.contains(&value.as_str()) {
            self.add(field, message(locale, "validation.in", field));

            return None;
        }

        Some(value)
    }

    /// `sometimes|string|Rule::in([...])` — an empty string fails `string`, as mutable rules do.
    fn one_of(&mut self, input: &Incoming, field: &str, allowed: &[&str], locale: &str) -> Option<String> {
        let Some(value) = input.get(field) else {
            return None;
        };
        let Some(value) = text_value(&value) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !allowed.contains(&value.as_str()) {
            self.add(field, message(locale, "validation.in", field));

            return None;
        }

        Some(value)
    }

    fn required_bounded_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        let value = input.get(field);
        if value.as_ref().is_none_or(|value| is_absent(value)) {
            self.add(field, message(locale, "validation.required", field));

            return None;
        }
        let Some(value) = value.and_then(|value| text_value(&value)) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    fn required_with_string(
        &mut self,
        input: &Incoming,
        field: &str,
        max: usize,
        locale: &str,
        required: bool,
    ) -> Option<String> {
        let leaf = leaf(field);
        let value = input.get(&leaf);
        if value.as_ref().is_none_or(|value| is_absent(value)) {
            if required {
                self.add(field, required_with_message(locale, field, "buyer"));
            }

            return None;
        }
        let Some(value) = value.and_then(|value| text_value(&value)) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    fn required_with_email(
        &mut self,
        input: &Incoming,
        field: &str,
        max: usize,
        locale: &str,
        required: bool,
    ) -> Option<String> {
        let leaf = leaf(field);
        let value = input.get(&leaf);
        if value.as_ref().is_none_or(|value| is_absent(value)) {
            if required {
                self.add(field, required_with_message(locale, field, "buyer"));
            }

            return None;
        }
        let Some(value) = value.and_then(|value| text_value(&value)) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if !looks_like_email(&value) {
            self.add(field, message(locale, "validation.email", field));

            return None;
        }
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    /// `sometimes|integer|min:|max:`.
    fn integer(&mut self, input: &Incoming, field: &str, min: Option<i64>, max: Option<i64>, locale: &str) -> Option<i64> {
        let value = input.get(field)?;
        let Some(number) = integer_from(&value) else {
            self.add(field, message(locale, "validation.integer", field));

            return None;
        };

        if let Some(min) = min
            && number < min
        {
            self.add(
                field,
                localization::get_with(locale, "validation.min.numeric", &[
                    (":attribute", attribute(field, locale)),
                    (":min", min.to_string()),
                ]),
            );

            return None;
        }
        if let Some(max) = max
            && number > max
        {
            self.add(
                field,
                localization::get_with(locale, "validation.max.numeric", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(number)
    }

    /// `sometimes|nullable|string|max:`.
    fn bounded_string(&mut self, input: &Incoming, field: &str, max: usize, locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }

        let Some(value) = text(input, field) else {
            self.add(field, message(locale, "validation.string", field));

            return None;
        };
        if value.chars().count() > max {
            self.add(
                field,
                localization::get_with(locale, "validation.max.string", &[
                    (":attribute", attribute(field, locale)),
                    (":max", max.to_string()),
                ]),
            );

            return None;
        }

        Some(value)
    }

    /// `sometimes|nullable|date`, kept as the calendar day it names so two dates compare as
    /// strings. An empty value is `null`, which `after_or_equal` treats as "no boundary".
    fn date(&mut self, input: &Incoming, field: &str, locale: &str) -> Option<String> {
        if self.is_absent(input, field) {
            return None;
        }

        let Some(value) = text(input, field) else {
            self.add(field, message(locale, "validation.date", field));

            return None;
        };
        let Some(day) = calendar_day(&value) else {
            self.add(field, message(locale, "validation.date", field));

            return None;
        };

        Some(day)
    }

    /// `after_or_equal:from`, compared only once both values parsed.
    fn after_or_equal(&mut self, field: &str, value: Option<&str>, other: &str, boundary: Option<&str>, locale: &str) {
        let (Some(value), Some(boundary)) = (value, boundary) else {
            return;
        };

        if value < boundary {
            self.add(
                field,
                localization::get_with(locale, "validation.after_or_equal", &[
                    (":attribute", attribute(field, locale)),
                    (":date", attribute(other, locale)),
                ]),
            );
        }
    }

    fn is_absent(&self, input: &Incoming, field: &str) -> bool {
        input.get(field).is_none_or(|value| is_absent(&value))
    }
}

fn is_absent(value: &serde_json::Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

/// Laravel's `required` emptiness: null, blank string, empty array/object; `false`/`0` pass.
fn is_blank_for_required(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn text(input: &Incoming, field: &str) -> Option<String> {
    input.get(field).and_then(|value| text_value(&value))
}

fn text_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn integer(input: &Incoming, field: &str) -> Option<i64> {
    input.get(field).and_then(|value| integer_from(&value))
}

fn integer_from(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            let float = number.as_f64()?;
            (float.fract() == 0.0).then_some(float as i64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// `Carbon::parse($value)` to the calendar day it names, `YYYY-MM-DD`.
fn calendar_day(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let date = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
    let mut parts = date.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn attribute(field: &str, locale: &str) -> String {
    let key = format!("validation.attributes.{field}");
    let name = localization::get(locale, &key);

    if name != key {
        return name;
    }

    if field.contains('.') {
        return field.to_owned();
    }

    field.replace('_', " ")
}

fn message(locale: &str, key: &str, field: &str) -> String {
    localization::get_with(locale, key, &[(":attribute", attribute(field, locale))])
}

fn required_with_message(locale: &str, field: &str, other: &str) -> String {
    localization::get_with(locale, "validation.required_with", &[
        (":attribute", attribute(field, locale)),
        (":values", attribute(other, locale)),
    ])
}

fn leaf(field: &str) -> String {
    field.rsplit('.').next().unwrap_or(field).to_owned()
}

fn looks_like_email(value: &str) -> bool {
    let value = value.trim();
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && !domain.contains('@') && domain.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(value: Value) -> Incoming {
        Incoming::Json(value)
    }

    #[test]
    fn the_list_request_accepts_only_the_query_display_mode() {
        let request = IndexInvoice::validate(&input(json!({ "display_mode": "query", "page": "2" })), "en")
            .expect("valid");
        assert_eq!(request.display_mode.as_deref(), Some("query"));
        assert_eq!(request.page, Some(2));
        assert!(request.wants_query_paging());

        let errors = IndexInvoice::validate(&input(json!({ "display_mode": "full" })), "en").unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "display_mode": ["The selected display mode is invalid."] })
        );
    }

    #[test]
    fn a_blank_search_is_not_sent_and_a_page_below_one_is_refused() {
        let request = IndexInvoice::validate(&input(json!({ "search": "", "page": 1 })), "en").expect("valid");
        assert_eq!(request.search.as_deref(), Some(""));
        assert!(request.wants_query_paging(), "`page` is present");

        let blank = IndexInvoice::validate(&input(json!({ "search": "" })), "en").expect("valid");
        assert!(!blank.wants_query_paging(), "`search` is not filled");

        let errors = IndexInvoice::validate(&input(json!({ "page": 0 })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "page": ["The page field must be at least 1."] }));
    }

    #[test]
    fn the_export_status_is_nullable_and_the_window_must_be_ordered() {
        let request = ExportInvoice::validate(
            &input(json!({ "status": "paid", "paid_from": "2026-01-01", "paid_to": "2026-01-31" })),
            "en",
        )
        .expect("valid");
        assert_eq!(request.status.as_deref(), Some("paid"));
        assert_eq!(request.paid_from.as_deref(), Some("2026-01-01"));

        let blank = ExportInvoice::validate(&input(json!({ "status": "" })), "en").expect("blank is absent");
        assert_eq!(blank.status, None);

        let errors = ExportInvoice::validate(
            &input(json!({ "paid_from": "2026-02-01", "paid_to": "2026-01-01" })),
            "en",
        )
        .unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "paid_to": ["The paid to field must be a date after or equal to paid from."] })
        );
    }

    #[test]
    fn an_export_status_outside_the_list_is_an_in_miss() {
        let errors = ExportInvoice::validate(&input(json!({ "status": "nope" })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "status": ["The selected status is invalid."] }));
    }

    #[test]
    fn the_income_request_defaults_the_basis_and_caps_per_page() {
        let request = PaymentIncome::validate(&input(json!({ "basis": "withdrawable_at", "per_page": 50 })), "en")
            .expect("valid");
        assert_eq!(request.resolved_basis(), "withdrawable_at");
        assert_eq!(request.per_page_or_default(), 50);

        let default = PaymentIncome::validate(&input(json!({})), "en").expect("valid");
        assert_eq!(default.resolved_basis(), "paid_at");
        assert_eq!(default.per_page_or_default(), 20);

        let errors = PaymentIncome::validate(&input(json!({ "per_page": 0 })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "per_page": ["The per page field must be at least 1."] }));
    }

    #[laravel::test]
    async fn invoice_channel_checkout_refuses_a_bad_channel_and_buyer_shape() {
        let errors = InvoiceChannelCheckout::validate(&input(json!({})), "en", 99)
            .await
            .unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "channel_code": ["The channel code field is required."] })
        );
    }

    #[test]
    fn invoice_channel_checkout_validates_buyer_fields_when_present() {
        // An empty `buyer` is "not present" for `required_with:buyer`, so no nested rule fires.
        assert!(InvoiceChannelCheckout::validate_buyer_rules(
            &input(json!({ "channel_code": "va_bca", "buyer": {} })),
            "en",
            99,
        )
        .is_ok());

        let errors = InvoiceChannelCheckout::validate_buyer_rules(
            &input(json!({ "channel_code": "va_bca", "buyer": { "name": "Budi" } })),
            "en",
            99,
        )
        .unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({
                "buyer.email": ["The buyer.email field is required when buyer is present."],
                "buyer.phone": ["The buyer.phone field is required when buyer is present."]
            })
        );
    }

    #[test]
    fn invoice_channel_checkout_refuses_a_non_array_buyer() {
        let errors = InvoiceChannelCheckout::validate_buyer_rules(
            &input(json!({ "channel_code": "va_bca", "buyer": "x" })),
            "en",
            99,
        )
        .unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({
                "buyer": ["The buyer field must be an array."],
                "buyer.name": ["The buyer.name field is required when buyer is present."],
                "buyer.email": ["The buyer.email field is required when buyer is present."],
                "buyer.phone": ["The buyer.phone field is required when buyer is present."]
            })
        );
    }

    #[test]
    fn a_bad_gateway_and_an_unordered_window_answer_their_own_rules() {
        let errors = PaymentIncome::validate(&input(json!({ "gateway": "stripe" })), "en").unwrap_err();
        assert_eq!(errors.to_array(), json!({ "gateway": ["The selected gateway is invalid."] }));

        let errors = PaymentIncome::validate(
            &input(json!({ "from": "2026-02-01", "to": "2026-01-01" })),
            "en",
        )
        .unwrap_err();
        assert_eq!(
            errors.to_array(),
            json!({ "to": ["The to field must be a date after or equal to from."] })
        );
    }
}
